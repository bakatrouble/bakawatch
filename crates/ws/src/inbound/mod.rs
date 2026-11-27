//! Inbound dispatch: typed message → handler → room backend.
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

mod join;
mod local_media;
mod playback;

mod playlist;
mod presence_media;

use std::collections::HashSet;

use axum::extract::FromRequestParts;
use axum::extract::ws::Message;
use axum::http::request::Parts;
use tokio::sync::mpsc;

use bakawatch_realtime::hub::rooms::SocketId;

use crate::WsState;
use bakawatch_ratelimit::room::RoomUser;
use bakawatch_realtime::dispatch::join::SessionKind;
use bakawatch_realtime::dispatch::router::{RouteOutcome, error_event};
use bakawatch_schema::room::Role;
use bakawatch_schema::ws::{ClientMessage, ServerMessage};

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
        }
    }
}

/// Queue-cap shutdown: `false` when `out_tx` is full and the socket must die
/// with close code 1013 (see `transport`).
async fn send_values(
    out_tx: &mpsc::Sender<axum::extract::ws::Message>,
    events: Vec<ServerMessage>,
) -> bool {
    use axum::extract::ws::Message;
    for event in events {
        if let ServerMessage::RoomError(error) = &event {
            bakawatch_telemetry::ws_span::record_nack(&error.payload.code);
        }
        if out_tx
            .try_send(Message::Text(event.into_text().into()))
            .is_err()
        {
            return false;
        }
    }
    true
}

/// `room:error` code of a direct router reply, read off the typed variant.
/// Every `Reply` outcome is built by [`error_event`], so this matches; any
/// other reply reports as a plain reply.
#[must_use]
pub fn reply_code(events: &[ServerMessage]) -> String {
    events.first().map_or_else(
        || "reply".to_owned(),
        |event| match event {
            ServerMessage::RoomError(error) => error.payload.code.clone(),
            _ => "reply".to_owned(),
        },
    )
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

/// The `room:join` payload identity, used for WS rate-limit keys when the
/// socket has not joined yet.
fn join_user_id(msg: &ClientMessage) -> Option<String> {
    let ClientMessage::RoomJoin(join) = msg else {
        return None;
    };
    join.user_id.clone()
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

impl SocketState {
    /// The sender's room slug: the message envelope's `roomId` when present (the
    /// join message carries it before the socket has joined anything), else the
    /// socket's joined room. Every value here is a slug or a join attempt.
    pub(crate) fn room_for_message(&self, msg: &ClientMessage) -> Option<String> {
        msg.room_slug()
            .or_else(|| self.rooms.iter().next().cloned())
    }
}

impl WsState {
    /// Run the route's handler and collect its outcome. The local-media relay
    /// messages have no router handler and never reach here.
    async fn run_route(
        &self,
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
                    ok: send_values(out_tx, events).await,
                    outcome: code,
                })
            }
            RouteOutcome::Join => {
                let ClientMessage::RoomJoin(inner) = msg else {
                    return RouteReply::InvalidPayload;
                };
                RouteReply::Completed(RouteRun {
                    ok: self.handle_join(out_tx, sock, session, inner).await,
                    outcome: "join".to_owned(),
                })
            }
            RouteOutcome::Playback(op) => RouteReply::Completed(RouteRun {
                ok: self.handle_playback(out_tx, sock, msg, op).await,
                outcome: "playback".to_owned(),
            }),
            RouteOutcome::Playlist => RouteReply::Completed(RouteRun {
                ok: Box::pin(self.handle_playlist(out_tx, sock, msg)).await,
                outcome: "playlist".to_owned(),
            }),
            RouteOutcome::PlaylistPreview => {
                let ClientMessage::PlaylistPreview(inner) = msg else {
                    return RouteReply::InvalidPayload;
                };
                RouteReply::Completed(RouteRun {
                    ok: self.handle_playlist_preview(out_tx, sock, inner).await,
                    outcome: "playlist_preview".to_owned(),
                })
            }
            RouteOutcome::ParticipantUpdate => {
                let ClientMessage::ParticipantUpdate(inner) = msg else {
                    return RouteReply::InvalidPayload;
                };
                RouteReply::Completed(RouteRun {
                    ok: self.handle_participant_update(out_tx, sock, inner).await,
                    outcome: "participant_update".to_owned(),
                })
            }
            RouteOutcome::SeekPreview => {
                let ClientMessage::SeekPreview(inner) = msg else {
                    return RouteReply::InvalidPayload;
                };
                RouteReply::Completed(RouteRun {
                    ok: self.handle_seek_preview(out_tx, sock, inner).await,
                    outcome: "seek_preview".to_owned(),
                })
            }
            RouteOutcome::CursorPoint => {
                let ClientMessage::CursorPoint(inner) = msg else {
                    return RouteReply::InvalidPayload;
                };
                RouteReply::Completed(RouteRun {
                    ok: self.handle_cursor_point(out_tx, sock, inner).await,
                    outcome: "cursor_point".to_owned(),
                })
            }
            RouteOutcome::ViewerPreferences => {
                let ClientMessage::ViewerMediaPreferences(inner) = msg else {
                    return RouteReply::InvalidPayload;
                };
                RouteReply::Completed(RouteRun {
                    ok: self.handle_viewer_preferences(out_tx, sock, inner).await,
                    outcome: "viewer_preferences".to_owned(),
                })
            }
        }
    }
}

impl WsState {
    /// Handlers with no router entry; `Some` ends the dispatch with their result.
    async fn dispatch_direct(
        &self,
        out_tx: &mpsc::Sender<Message>,
        sock: &mut SocketState,
        msg: &ClientMessage,
    ) -> Option<bool> {
        // local-media local-file relay: `local-media:chunk` completes a parked provider
        // read, `local-media:ready` publishes relay meta + provider presence,
        // `viewer:remint` rotates the range-route capability. None has a router
        // handler; all are mutation-gated here like the router would.
        match msg {
            ClientMessage::LocalMediaChunk(inner) => {
                Some(self.handle_local_chunk(out_tx, sock, inner).await)
            }
            ClientMessage::LocalMediaReady(inner) => {
                Some(self.handle_local_ready(out_tx, sock, inner).await)
            }
            ClientMessage::ViewerRemint(inner) => {
                Some(self.handle_viewer_remint(out_tx, sock, inner).await)
            }
            _ => None,
        }
    }
}

impl SocketState {
    /// Identity for `(room, user)` rate-limit buckets: the joined account first,
    /// else the envelope's identity.
    fn rate_limit_user(&self, msg: &ClientMessage) -> Option<String> {
        self.user_id.clone().or_else(|| {
            msg.source_user_id()
                .or_else(|| join_user_id(msg))
                .filter(|u| !u.trim().is_empty())
        })
    }
}

impl WsState {
    /// Route one validated, de-duplicated message and answer on this socket.
    ///
    /// Room-wide effects (`room:control`) are fanned out with the room id; the
    /// joining socket receives them through its own fan-out subscription.
    /// Returns `false` when the outbound queue overflowed and the socket must
    /// close with 1013.
    pub async fn dispatch_inbound_envelope(
        &self,
        out_tx: &mpsc::Sender<Message>,
        sock: &mut SocketState,
        session: &Option<tower_sessions::Session>,
        msg: ClientMessage,
    ) -> bool {
        if let Some(ok) = self.dispatch_direct(out_tx, sock, &msg).await {
            return ok;
        }
        let room = sock.room_for_message(&msg);
        let user = sock.rate_limit_user(&msg);
        let key = route_key(room.as_deref(), user.as_deref());
        let started = std::time::Instant::now();
        // The `ws.inbound` span (created by the transport) carries the room slug
        // when it was known up front; fill it in here otherwise so every
        // dispatched message records its room.
        if let Some(room) = room.as_deref() {
            tracing::Span::current().record("room", room);
        }
        let msg_type = msg.message_type();
        let routed = self
            .run_route(
                out_tx,
                sock,
                session.as_ref(),
                &msg,
                self.router().route(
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
                return send_values(out_tx, vec![error_event("invalid_payload", None)]).await;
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
}
