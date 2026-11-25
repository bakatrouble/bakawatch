//! Inbound dispatch: typed message → handler → room backend (T09).
//!
//! The wire envelope is flat:
//! `{type, requestId?, sourceUserId?, …fields inline}`. Inbound text frames
//! parse once into the typed [`ClientMessage`] union; a failed
//! parse answers `invalid_payload` when a `type` is present (unknown or
//! removed types land here too) and is ignored otherwise. Dispatch matches
//! on the enum — no per-field peeks, no string-keyed router table.
//!
//! `room:join` resolves the account caller from the session (when the session
//! layer is mounted), runs the backend join flow, sends snapshot +
//! capabilities back on the joining socket, and fans `room:control` out to
//! the room. Anything the router answers directly is sent back on the
//! sender's socket only.
mod cursor_point;
#[cfg(test)]
mod cursor_point_tests;
mod join;
mod local_media;
mod playback;
#[cfg(test)]
mod playback_tests;
mod playlist;
mod presence_media;
#[cfg(test)]
mod presence_media_tests;

use std::collections::HashSet;

use axum::extract::FromRequestParts;
use axum::extract::ws::Message;
use axum::http::request::Parts;
use serde_json::Value;
use tokio::sync::mpsc;

use bakawatch_realtime::hub::rooms::SocketId;

use crate::WsState;
use bakawatch_ratelimit::room::RoomUser;
use bakawatch_realtime::dispatch::join::SessionKind;
use bakawatch_realtime::dispatch::router::{RouteOutcome, error_event};
use bakawatch_schema::room::Role;
use bakawatch_schema::shared::RoomErrorMessage;
use bakawatch_schema::ws::ClientMessage;

use cursor_point::handle_cursor_point;
use join::{handle_join, handle_room_delete};
pub(crate) use local_media::handle_binary_chunk;
use local_media::{
    handle_abr_publish, handle_local_chunk, handle_local_ready, handle_viewer_remint,
};
use playback::handle_playback;
use playlist::{handle_playlist, handle_playlist_preview};
use presence_media::{handle_participant_update, handle_seek_preview, handle_viewer_preferences};

/// Session for this socket, when the session layer is mounted.
///
/// axum 0.8's `Option<T>` extractor needs `OptionalFromRequestParts`, which
/// `tower_sessions::Session` does not implement — so this newtype reads the
/// same request extension the `Session` extractor itself uses. Without the
/// layer (tests, or a server started without Valkey) the extension is absent
/// and the socket joins anonymously only.
pub struct MaybeSession(pub Option<tower_sessions::Session>);

#[allow(
    clippy::unused_async_trait_impl,
    reason = "axum extractor trait requires async; this one only reads extensions."
)]
impl<S> FromRequestParts<S> for MaybeSession
where
    S: Send + Sync,
{
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        Ok(MaybeSession(
            parts.extensions.get::<tower_sessions::Session>().cloned(),
        ))
    }
}

/// Per-socket join state: registry id, joined rooms, and the identity used
/// for WS rate-limit keys (account uid, else the anonymous `userId`).
/// `session_kind` and `role` come from the last successful `room:join` and
/// feed the mutation gate in [`RouteOutcome`] routing; unjoined sockets stay
/// `room` / `guest`, which denies every mutation (fail-closed).
pub struct SocketState {
    /// Registry id for [`crate::RoomRegistry`] membership.
    pub id: SocketId,
    /// Rooms this socket joined (fan-out filter).
    pub rooms: HashSet<String>,
    /// Identity for per-`(room, user)` buckets.
    pub user_id: Option<String>,
    /// Surface the socket joined as.
    pub session_kind: SessionKind,
    /// Room role of the socket's identity.
    pub role: Role,
    /// Caller proven at the last successful `room:join` (account or
    /// anonymous pair); used by `room:delete` for the ownership check.
    pub caller: Option<bakawatch_schema::room::caller::Caller>,
}

impl SocketState {
    /// Fresh unjoined socket state.
    #[must_use]
    pub fn new(id: SocketId) -> Self {
        Self {
            id,
            rooms: HashSet::new(),
            user_id: None,
            session_kind: SessionKind::Room,
            role: Role::Guest,
            caller: None,
        }
    }
}

/// The sender's room slug: the message envelope's `roomId` when present (the
/// join message carries it before the socket has joined anything), else the
/// socket's joined room. Every value here is a slug or a join attempt.
pub(crate) fn room_for_message(sock: &SocketState, msg: &ClientMessage) -> Option<String> {
    msg.room_slug()
        .or_else(|| sock.rooms.iter().next().cloned())
}

/// Queue-cap shutdown: `false` when `out_tx` is full and the socket must die
/// with close code 1013 (see `transport`).
async fn send_values(out_tx: &mpsc::Sender<axum::extract::ws::Message>, events: &[Value]) -> bool {
    use axum::extract::ws::Message;
    for event in events {
        let refusal = event.get("type").and_then(Value::as_str) == Some("room:error");
        if let Some(code) = refusal
            .then(|| event.pointer("/payload/code").and_then(Value::as_str))
            .flatten()
        {
            bakawatch_telemetry::ws_span::record_nack(code);
        }
        if out_tx
            .try_send(Message::Text(event.to_string().into()))
            .is_err()
        {
            return false;
        }
    }
    true
}

/// `room:error` code of a direct router reply, read through the typed S2C
/// struct. Every `Reply` outcome is built by [`error_event`], so this decode
/// always succeeds; anything else reports as a plain reply.
fn reply_code(events: &[Value]) -> String {
    events
        .first()
        .and_then(|event| serde_json::from_value::<RoomErrorMessage>(event.clone()).ok())
        .map_or_else(|| "reply".to_owned(), |msg| msg.payload.code)
}

/// Direct replies for a routed message: the socket-survival flag and the
/// outcome label recorded on the span.
struct RouteRun {
    ok: bool,
    outcome: String,
}

/// A route's answer. `InvalidPayload` means the typed payload did not match
/// the routed message; the dispatch sends that nack.
enum RouteReply {
    Completed(RouteRun),
    InvalidPayload,
}

/// Run the route's handler and collect its outcome. `room:delete` (T25) and
/// the L01/L03 relay messages have no router handler and never reach here.
async fn run_route(
    state: &WsState,
    out_tx: &mpsc::Sender<Message>,
    sock: &mut SocketState,
    session: Option<&tower_sessions::Session>,
    msg: &ClientMessage,
    route: RouteOutcome,
) -> RouteReply {
    match route {
        RouteOutcome::Reply(events) => {
            let code = reply_code(&events);
            RouteReply::Completed(RouteRun {
                ok: send_values(out_tx, &events).await,
                outcome: code,
            })
        }
        RouteOutcome::Join => {
            let ClientMessage::RoomJoin(inner) = msg else {
                return RouteReply::InvalidPayload;
            };
            RouteReply::Completed(RouteRun {
                ok: handle_join(state, out_tx, sock, session, inner).await,
                outcome: "join".to_owned(),
            })
        }
        RouteOutcome::Playback(op) => RouteReply::Completed(RouteRun {
            ok: handle_playback(state, out_tx, sock, msg, op).await,
            outcome: "playback".to_owned(),
        }),
        RouteOutcome::Playlist => RouteReply::Completed(RouteRun {
            ok: Box::pin(handle_playlist(state, out_tx, sock, msg)).await,
            outcome: "playlist".to_owned(),
        }),
        RouteOutcome::PlaylistPreview => {
            let ClientMessage::PlaylistPreview(inner) = msg else {
                return RouteReply::InvalidPayload;
            };
            RouteReply::Completed(RouteRun {
                ok: handle_playlist_preview(state, out_tx, sock, inner).await,
                outcome: "playlist_preview".to_owned(),
            })
        }
        RouteOutcome::Signal => {
            let ClientMessage::LocalMediaSignal(inner) = msg else {
                return RouteReply::InvalidPayload;
            };
            RouteReply::Completed(RouteRun {
                ok: super::signal::handle_webrtc_signal(state, out_tx, sock, inner).await,
                outcome: "signal".to_owned(),
            })
        }
        RouteOutcome::ParticipantUpdate => {
            let ClientMessage::ParticipantUpdate(inner) = msg else {
                return RouteReply::InvalidPayload;
            };
            RouteReply::Completed(RouteRun {
                ok: handle_participant_update(state, out_tx, sock, inner).await,
                outcome: "participant_update".to_owned(),
            })
        }
        RouteOutcome::SeekPreview => {
            let ClientMessage::SeekPreview(inner) = msg else {
                return RouteReply::InvalidPayload;
            };
            RouteReply::Completed(RouteRun {
                ok: handle_seek_preview(state, out_tx, sock, inner).await,
                outcome: "seek_preview".to_owned(),
            })
        }
        RouteOutcome::CursorPoint => {
            let ClientMessage::CursorPoint(inner) = msg else {
                return RouteReply::InvalidPayload;
            };
            RouteReply::Completed(RouteRun {
                ok: handle_cursor_point(state, out_tx, sock, inner).await,
                outcome: "cursor_point".to_owned(),
            })
        }
        RouteOutcome::ViewerPreferences => {
            let ClientMessage::ViewerMediaPreferences(inner) = msg else {
                return RouteReply::InvalidPayload;
            };
            RouteReply::Completed(RouteRun {
                ok: handle_viewer_preferences(state, out_tx, sock, inner).await,
                outcome: "viewer_preferences".to_owned(),
            })
        }
    }
}

/// Handlers with no router entry; `Some` ends the dispatch with their result.
async fn dispatch_direct(
    state: &WsState,
    out_tx: &mpsc::Sender<Message>,
    sock: &mut SocketState,
    msg: &ClientMessage,
) -> Option<bool> {
    // `room:delete` (T25) is handled here: the router has no handler for it
    // and would nack `invalid_payload`. The gate already restricts it to
    // owners.
    // L01 local-file relay: `local-media:chunk` completes a parked provider
    // read, `local-media:ready` publishes relay meta + provider presence,
    // `viewer:remint` rotates the range-route capability. L03 adds
    // `local-media:abr:publish` (ABR record + snapshot fan-out + ready
    // reply). None has a router handler; all are mutation-gated here like
    // the router would.
    match msg {
        ClientMessage::RoomDelete(inner) => {
            Some(handle_room_delete(state, out_tx, sock, inner).await)
        }
        ClientMessage::LocalMediaChunk(inner) => {
            Some(handle_local_chunk(state, out_tx, sock, inner).await)
        }
        ClientMessage::LocalMediaReady(inner) => {
            Some(handle_local_ready(state, out_tx, sock, inner).await)
        }
        ClientMessage::LocalMediaAbrPublish(inner) => {
            Some(handle_abr_publish(state, out_tx, sock, inner).await)
        }
        ClientMessage::ViewerRemint(inner) => {
            Some(handle_viewer_remint(state, out_tx, sock, inner).await)
        }
        _ => None,
    }
}

/// The `room:join` payload identity, used for WS rate-limit keys when the
/// socket has not joined yet.
fn join_user_id(msg: &ClientMessage) -> Option<String> {
    let ClientMessage::RoomJoin(join) = msg else {
        return None;
    };
    join.user_id.clone()
}

/// Identity for `(room, user)` rate-limit buckets: the joined account first,
/// else the envelope's identity.
fn rate_limit_user(sock: &SocketState, msg: &ClientMessage) -> Option<String> {
    sock.user_id.clone().or_else(|| {
        msg.source_user_id()
            .or_else(|| join_user_id(msg))
            .filter(|u| !u.trim().is_empty())
    })
}

/// Route one validated, de-duplicated message and answer on this socket.
///
/// Room-wide effects (`room:control`) are fanned out with the room id; the
/// joining socket receives them through its own fan-out subscription.
/// Returns `false` when the outbound queue overflowed and the socket must
/// close with 1013.
pub async fn dispatch_inbound_envelope(
    state: &WsState,
    out_tx: &mpsc::Sender<Message>,
    sock: &mut SocketState,
    session: &Option<tower_sessions::Session>,
    msg: ClientMessage,
) -> bool {
    if let Some(ok) = dispatch_direct(state, out_tx, sock, &msg).await {
        return ok;
    }
    let room = room_for_message(sock, &msg);
    let user = rate_limit_user(sock, &msg);
    let key = route_key(room.as_deref(), user.as_deref());
    let started = std::time::Instant::now();
    // The `ws.inbound` span (created by the transport) carries the room slug
    // when it was known up front; fill it in here otherwise so every
    // dispatched message records its room.
    if let Some(room) = room.as_deref() {
        tracing::Span::current().record("room", room);
    }
    let msg_type = msg.message_type();
    let routed = run_route(
        state,
        out_tx,
        sock,
        session.as_ref(),
        &msg,
        state.router().route(
            msg_type,
            msg.rate_limit_kind(),
            key.as_ref(),
            sock.session_kind,
            sock.role,
        ),
    )
    .await;
    let (ok, outcome) = match routed {
        RouteReply::Completed(run) => (run.ok, run.outcome),
        RouteReply::InvalidPayload => {
            return send_values(out_tx, &[error_event("invalid_payload", None)]).await;
        }
    };
    tracing::Span::current().record("ws_outcome", &outcome);
    log_dispatch(
        msg_type,
        &outcome,
        started,
        room.as_deref(),
        user.as_deref(),
    );
    ok
}

/// The WS rate-limit bucket of a message: `(room, user)` when both are known.
fn route_key(room: Option<&str>, user: Option<&str>) -> Option<RoomUser> {
    match (room, user) {
        (Some(room), Some(user)) => Some(RoomUser::new(room, user)),
        _ => None,
    }
}

fn log_dispatch(
    msg_type: &str,
    outcome: &str,
    started: std::time::Instant,
    room: Option<&str>,
    user: Option<&str>,
) {
    tracing::debug!(
        msg_type = %msg_type,
        outcome = %outcome,
        elapsed_ms = started.elapsed().as_millis(),
        room = ?room.map(|id| bakawatch_telemetry::redact::redact("roomId", id)),
        user = ?user.map(|id| bakawatch_telemetry::redact::redact("userId", id)),
        "ws dispatch"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(value: Value) -> ClientMessage {
        serde_json::from_value(value).expect("valid client message")
    }

    #[test]
    fn typed_message_parses_flat_fields() {
        let msg = typed(serde_json::json!({
            "type": "room:join",
            "requestId": "r1",
            "sourceUserId": "u1",
            "roomId": "room-9",
            "username": "alice",
        }));
        let ClientMessage::RoomJoin(join) = &msg else {
            panic!("room:join must parse to its variant");
        };
        assert_eq!(msg.message_type(), "room:join");
        assert_eq!(msg.request_id(), Some("r1"));
        assert_eq!(msg.source_user_id().as_deref(), Some("u1"));
        assert_eq!(msg.room_slug().as_deref(), Some("room-9"));
        assert_eq!(join.username.as_deref(), Some("alice"));
        assert_eq!(join.envelope.request_id.as_deref(), Some("r1"));
    }

    #[test]
    fn typed_message_allows_minimal_shape() {
        let msg = typed(serde_json::json!({"type": "participant:update"}));
        assert_eq!(msg.message_type(), "participant:update");
        assert!(msg.request_id().is_none());
        assert!(msg.room_slug().is_none());
    }

    #[test]
    fn typed_message_rejects_missing_type() {
        assert!(
            serde_json::from_value::<ClientMessage>(serde_json::json!({"requestId": "r1"}))
                .is_err()
        );
    }

    #[test]
    fn typed_message_rejects_unknown_type() {
        // Unknown types keep today's `invalid_payload` reply: the parse
        // fails and the transport nacks without routing.
        assert!(serde_json::from_value::<ClientMessage>(serde_json::json!({"type": "x"})).is_err());
        let reply = error_event("invalid_payload", None);
        assert_eq!(reply_code(&[reply]), "invalid_payload");
    }
}
