//! WS telemetry helpers.
//!
//! [`ws_message_span`] is the per-inbound-message span helper: the message
//! type (never the payload) plus the room slug when known.

/// One span per inbound WS message: the message type (never the payload)
/// plus the room slug when the sender's room is known (the join payload for
/// the first message, the socket's joined room after that). Dispatch records
/// the outcome (`ok`, nack code, `queue_full`) into `ws_outcome` and fills
/// in `room` when the transport could not resolve it yet.
pub fn ws_message_span(msg_type: &str, room: Option<&str>) -> tracing::Span {
    if let Some(room) = room {
        tracing::info_span!(
            "ws.inbound",
            ws_message_type = %msg_type,
            room = %room,
            ws_outcome = tracing::field::Empty
        )
    } else {
        tracing::info_span!(
            "ws.inbound",
            ws_message_type = %msg_type,
            room = tracing::field::Empty,
            ws_outcome = tracing::field::Empty
        )
    }
}
