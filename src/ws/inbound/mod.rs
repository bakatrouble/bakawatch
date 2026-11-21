//! Inbound dispatch: flat envelope → router → room backend (T09).
//!
//! The wire envelope is flat (`PLAN.md` §2.3):
//! `{type, requestId?, sourceUserId?, …fields inline}`. Unknown fields ride
//! along in [`InboundEnvelope::fields`] so the contract stays
//! forward-compatible; a missing `type` rejects the frame. The field map is
//! handed to the dispatch router as the message payload.
//!
//! `room:join` resolves the account caller from the session (when the session
//! layer is mounted), runs the backend join flow, sends snapshot +
//! capabilities back on the joining socket, and fans `room:control` out to
//! the room. Anything the router answers directly is sent back on the
//! sender's socket only.
mod join;
mod local_media;
mod playback;
mod playlist;
mod presence_media;

use std::collections::{HashMap, HashSet};

use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use serde::Deserialize;
use serde_json::Value;
use tokio::sync::mpsc;

use super::{SocketId, WsState};
use crate::ratelimit::keys::RoomUser;
use crate::realtime::admission::{Caller, SiteRole};
use crate::realtime::dispatch::join::SessionKind;
use crate::realtime::dispatch::router::RouteOutcome;
use crate::realtime::state::Role;

use join::{handle_join, handle_room_delete};
pub(crate) use local_media::handle_binary_chunk;
use local_media::{
    handle_abr_publish, handle_local_chunk, handle_local_ready, handle_viewer_remint,
};
use playback::handle_playback;
use playlist::{handle_playlist, handle_playlist_import, handle_playlist_preview};
use presence_media::{handle_participant_update, handle_seek_preview, handle_viewer_preferences};

/// Session for this socket, when the session layer is mounted.
///
/// axum 0.8's `Option<T>` extractor needs `OptionalFromRequestParts`, which
/// `tower_sessions::Session` does not implement — so this newtype reads the
/// same request extension the `Session` extractor itself uses. Without the
/// layer (tests, or a server started without Valkey) the extension is absent
/// and the socket joins anonymously only.
pub struct MaybeSession(pub Option<tower_sessions::Session>);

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
    /// Registry id for [`crate::ws::RoomRegistry`] membership.
    pub id: SocketId,
    /// Rooms this socket joined (fan-out filter).
    pub rooms: HashSet<String>,
    /// Identity for per-`(room, user)` buckets.
    pub user_id: Option<String>,
    /// Surface the socket joined as (`PLAN.md` §2.3).
    pub session_kind: SessionKind,
    /// Room role of the socket's identity (§2.4).
    pub role: Role,
    /// Caller proven at the last successful `room:join` (account or
    /// anonymous pair); used by `room:delete` for the ownership check.
    pub caller: Option<crate::realtime::admission::Caller>,
}

impl SocketState {
    /// Fresh unjoined socket state.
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

/// Inbound envelope shape (PLAN §2.3, flat). `fields` holds every message
/// field inline and doubles as the dispatch payload.
#[derive(Clone, Debug, Deserialize)]
pub struct InboundEnvelope {
    /// Message name, e.g. `room:join`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Client-supplied id used for dedupe.
    #[serde(default, rename = "requestId")]
    pub request_id: Option<String>,
    /// Sender identity, when present.
    #[serde(default, rename = "sourceUserId")]
    pub source_user_id: Option<String>,
    /// All remaining message fields, inline.
    #[serde(flatten)]
    pub fields: HashMap<String, Value>,
}

impl InboundEnvelope {
    /// The inline fields as the dispatch payload object.
    #[must_use]
    pub fn payload(&self) -> Value {
        Value::Object(
            self.fields
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
        )
    }

    /// The flat wire object: the message type, the envelope meta, and the
    /// inline fields side by side. Handlers decode their `ws::schema` struct
    /// from this value so a shape violation nacks `invalid_payload` exactly
    /// where the earlier field reads did.
    #[must_use]
    pub fn wire_value(&self) -> Value {
        let mut map = serde_json::Map::with_capacity(self.fields.len() + 3);
        map.insert("type".to_owned(), Value::String(self.msg_type.clone()));
        if let Some(request_id) = &self.request_id {
            map.insert("requestId".to_owned(), Value::String(request_id.clone()));
        }
        if let Some(source_user_id) = &self.source_user_id {
            map.insert(
                "sourceUserId".to_owned(),
                Value::String(source_user_id.clone()),
            );
        }
        for (key, value) in &self.fields {
            map.insert(key.clone(), value.clone());
        }
        Value::Object(map)
    }
}

/// Decode the flat envelope ([`InboundEnvelope::wire_value`]) through the
/// message's `ws::schema` struct. `Err` is the wire-shaped decode failure;
/// every handler maps it to the existing `invalid_payload` path.
pub(crate) fn decode_envelope<T>(envelope: &InboundEnvelope) -> Result<T, serde_json::Error>
where
    T: serde::de::DeserializeOwned,
{
    serde_json::from_value(envelope.wire_value())
}

/// The sender's room slug: the payload's `roomId` when present (the join
/// payload carries it before the socket has joined anything), else the
/// socket's joined room. Every value here is a slug or a join attempt.
pub(crate) fn room_for_envelope(sock: &SocketState, envelope: &InboundEnvelope) -> Option<String> {
    envelope
        .fields
        .get("roomId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| sock.rooms.iter().next().cloned())
}

/// Queue-cap shutdown: `false` when `out_tx` is full and the socket must die
/// with close code 1013 (see `transport`).
async fn send_values(out_tx: &mpsc::Sender<axum::extract::ws::Message>, events: &[Value]) -> bool {
    use axum::extract::ws::Message;
    for event in events {
        if out_tx
            .try_send(Message::Text(event.to_string().into()))
            .is_err()
        {
            return false;
        }
    }
    true
}

/// Route one validated, de-duplicated envelope and answer on this socket.
///
/// Room-wide effects (`room:control`) are fanned out with the room id; the
/// joining socket receives them through its own fan-out subscription.
/// Returns `false` when the outbound queue overflowed and the socket must
/// close with 1013.
pub async fn dispatch_inbound_envelope(
    state: &WsState,
    out_tx: &mpsc::Sender<axum::extract::ws::Message>,
    sock: &mut SocketState,
    session: &Option<tower_sessions::Session>,
    envelope: InboundEnvelope,
) -> bool {
    // `room:delete` (T25) is handled here: the router (T09) has no handler
    // for it and would nack `invalid_payload`. The gate already restricts it
    // to owners.
    if envelope.msg_type == "room:delete" {
        return handle_room_delete(state, out_tx, sock, &envelope).await;
    }
    // L01 local-file relay: `local-media:chunk` completes a parked provider
    // read, `local-media:ready` publishes relay meta + provider presence,
    // `viewer:remint` rotates the range-route capability. L03 adds
    // `local-media:abr:publish` (ABR record + snapshot fan-out + ready
    // reply). None has a router handler; all are mutation-gated here like
    // the router would.
    if envelope.msg_type == "local-media:chunk" {
        return handle_local_chunk(state, out_tx, sock, &envelope).await;
    }
    if envelope.msg_type == "local-media:ready" {
        return handle_local_ready(state, out_tx, sock, &envelope).await;
    }
    if envelope.msg_type == "local-media:abr:publish" {
        return handle_abr_publish(state, out_tx, sock, &envelope).await;
    }
    if envelope.msg_type == "viewer:remint" {
        return handle_viewer_remint(state, out_tx, sock, &envelope).await;
    }
    let room = room_for_envelope(sock, &envelope);
    let user = sock.user_id.clone().or_else(|| {
        envelope
            .source_user_id
            .clone()
            .or_else(|| {
                envelope
                    .fields
                    .get("userId")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            })
            .filter(|u| !u.trim().is_empty())
    });
    let key = match (&room, &user) {
        (Some(room), Some(user)) => Some(RoomUser::new(room, user)),
        _ => None,
    };
    let started = std::time::Instant::now();
    // The `ws.inbound` span (created by the transport) carries the room slug
    // when it was known up front; fill it in here otherwise so every
    // dispatched message records its room (SYNC-149).
    if let Some(room) = room.as_deref() {
        tracing::Span::current().record("room", room);
    }
    // Site admins may set the YouTube iframe option in any room; resolved only
    // for that message type so ordinary traffic never reads the account store.
    let site_admin = envelope.msg_type == "room:youtube-iframe:set"
        && matches!(
            state.account_caller(session).await,
            Some(Caller::Account {
                site_role: SiteRole::Admin,
                ..
            })
        );
    let (ok, outcome) = match state.router().route_as(
        &envelope.msg_type,
        key.as_ref(),
        sock.session_kind,
        sock.role,
        site_admin,
    ) {
        RouteOutcome::Reply(events) => {
            let code = events
                .first()
                .and_then(|event| event["payload"]["code"].as_str())
                .unwrap_or("reply")
                .to_owned();
            (send_values(out_tx, &events).await, code)
        }
        RouteOutcome::Join => (
            handle_join(state, out_tx, sock, session, &envelope).await,
            "join".to_owned(),
        ),
        RouteOutcome::Playback(op) => (
            handle_playback(state, out_tx, sock, &envelope, op).await,
            "playback".to_owned(),
        ),
        RouteOutcome::Playlist => (
            handle_playlist(state, out_tx, sock, &envelope).await,
            "playlist".to_owned(),
        ),
        RouteOutcome::PlaylistPreview => (
            handle_playlist_preview(state, out_tx, sock, &envelope).await,
            "playlist_preview".to_owned(),
        ),
        RouteOutcome::PlaylistImport => (
            handle_playlist_import(state, out_tx, sock, &envelope).await,
            "playlist_import".to_owned(),
        ),
        RouteOutcome::Signal => (
            super::signal::handle_webrtc_signal(state, out_tx, sock, &envelope).await,
            "signal".to_owned(),
        ),
        RouteOutcome::ParticipantUpdate => (
            handle_participant_update(state, out_tx, sock, &envelope).await,
            "participant_update".to_owned(),
        ),
        RouteOutcome::SeekPreview => (
            handle_seek_preview(state, out_tx, sock, &envelope).await,
            "seek_preview".to_owned(),
        ),
        RouteOutcome::ViewerPreferences => (
            handle_viewer_preferences(state, out_tx, sock, &envelope).await,
            "viewer_preferences".to_owned(),
        ),
        RouteOutcome::RoomSecurity => (
            super::security::handle_room_security(state, out_tx, sock, &envelope, site_admin).await,
            "room_security".to_owned(),
        ),
        RouteOutcome::RoomSlugSet => (
            super::slug_rename::handle_room_slug_set(state, out_tx, sock, &envelope).await,
            "room_slug_set".to_owned(),
        ),
    };
    tracing::Span::current().record("ws_outcome", &outcome);
    tracing::debug!(
        msg_type = %envelope.msg_type,
        outcome = %outcome,
        elapsed_ms = started.elapsed().as_millis(),
        room = ?room.as_deref().map(|id| crate::telemetry::redact("roomId", id)),
        user = ?user.as_deref().map(|id| crate::telemetry::redact("userId", id)),
        "ws dispatch"
    );
    ok
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn envelope_parses_flat_fields() {
        let envelope: InboundEnvelope = serde_json::from_str(
            r#"{"type":"room:join","requestId":"r1","sourceUserId":"u1","roomId":"room-9","username":"alice"}"#,
        )
        .unwrap();
        assert_eq!(envelope.msg_type, "room:join");
        assert_eq!(envelope.request_id.as_deref(), Some("r1"));
        assert_eq!(envelope.source_user_id.as_deref(), Some("u1"));
        let payload = envelope.payload();
        assert_eq!(payload["roomId"], "room-9");
        assert_eq!(payload["username"], "alice");
        assert!(payload.get("requestId").is_none(), "meta is not a field");
    }

    #[test]
    fn envelope_allows_minimal_shape() {
        let envelope: InboundEnvelope = serde_json::from_str(r#"{"type":"x"}"#).unwrap();
        assert_eq!(envelope.msg_type, "x");
        assert!(envelope.request_id.is_none());
        assert_eq!(envelope.payload(), serde_json::json!({}));
    }

    #[test]
    fn envelope_rejects_missing_type() {
        assert!(serde_json::from_str::<InboundEnvelope>(r#"{"requestId":"r1"}"#).is_err());
    }
}
