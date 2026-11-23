//! Rate-bucket and gate-check helpers for [`Router`](super::Router).
//!
//! `ClientMessage::rate_limit_kind`
//! maps a hot message to its WS bucket; [`error_event`] builds the
//! `room:error` S2C envelope. [`Router::route`] consults both before reaching
//! the handler match.

use serde_json::Value;

use bakawatch_schema::shared::RoomErrorMessage;

/// `room:error` code for messages with no handler (or a bad envelope).
pub const INVALID_PAYLOAD_CODE: &str = "invalid_payload";
/// `room:error` code when a WS bucket denies the message.
pub const RATE_LIMITED_CODE: &str = "rate_limited";

// `room:error` S2C envelope. `retry_after_ms` is set on `rate_limited`
// so the client backs off; otherwise it is omitted.
//
/// @channel /api/ws
/// Receive a room error.
/// A mutation the server refused; the client keeps its state.
/// @tag room
/// @receive RoomError: $RoomErrorMessage
/// @openapi message RoomError
/// name: room:error
#[must_use]
pub fn error_event(code: &str, retry_after_ms: Option<u64>) -> Value {
    serde_json::to_value(RoomErrorMessage::new(code, retry_after_ms)).unwrap_or(Value::Null)
}

/// `room:error` S2C envelope with a failure reason (resolver/preview
/// failures). Built through the same [`RoomErrorMessage`] struct.
#[must_use]
pub fn error_event_with_reason(code: &str, reason: &str) -> Value {
    serde_json::to_value(RoomErrorMessage::with_reason(code, reason)).unwrap_or(Value::Null)
}
