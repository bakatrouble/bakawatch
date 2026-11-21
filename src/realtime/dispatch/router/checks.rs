//! Rate-bucket and gate-check helpers for [`Router`](super::Router).
//!
//! [`rate_limit_kind_for`] maps a hot message type to its WS bucket;
//! [`error_event`] builds the `room:error` S2C envelope. [`Router::route`]
//! consults both before reaching the handler table.

use serde_json::Value;

use crate::ratelimit::ws::WsMessageKind;
use crate::ws::schema::s2c_notices::{RoomErrorMessage, RoomErrorPayload};

/// `room:error` code for messages with no handler (or a bad envelope).
pub const INVALID_PAYLOAD_CODE: &str = "invalid_payload";
/// `room:error` code when a WS bucket denies the message.
pub const RATE_LIMITED_CODE: &str = "rate_limited";

/// Map a hot message type (§2.7) to its WS bucket. Returns `None` for
/// everything else, including `room:join` (join has no bucket).
#[must_use]
pub fn rate_limit_kind_for(msg_type: &str) -> Option<WsMessageKind> {
    match msg_type {
        "seek:preview" => Some(WsMessageKind::SeekPreview),
        "playback:seek" => Some(WsMessageKind::PlaybackSeek),
        "participant:update" => Some(WsMessageKind::ParticipantUpdate),
        // Old clients send the bare name; current contracts namespace it.
        "webrtc:signal" | "local-media:webrtc:signal" => Some(WsMessageKind::WebrtcSignal),
        "playlist:preview" => Some(WsMessageKind::PlaylistPreview),
        _ => None,
    }
}

/// `room:error` S2C envelope. `retry_after_ms` is set on `rate_limited`
/// so the client backs off; otherwise it is omitted.
#[must_use]
pub fn error_event(code: &str, retry_after_ms: Option<u64>) -> Value {
    let message = RoomErrorMessage {
        msg_type: "room:error".to_owned(),
        payload: RoomErrorPayload {
            code: code.to_owned(),
            reason: None,
            retry_after_ms,
        },
    };
    serde_json::to_value(message).unwrap_or(Value::Null)
}

/// `room:error` S2C envelope with a failure reason (resolver/preview
/// failures). Built through the same [`RoomErrorMessage`] struct.
#[must_use]
pub fn error_event_with_reason(code: &str, reason: &str) -> Value {
    let message = RoomErrorMessage {
        msg_type: "room:error".to_owned(),
        payload: RoomErrorPayload {
            code: code.to_owned(),
            reason: Some(reason.to_owned()),
            retry_after_ms: None,
        },
    };
    serde_json::to_value(message).unwrap_or(Value::Null)
}
