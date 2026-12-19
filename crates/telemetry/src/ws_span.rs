//! WS telemetry span helper: one span per inbound message.

/// One span per inbound WS message: the message type (never the payload)
/// plus the room slug when the sender's room is known (the join payload for
/// the first message, the socket's joined room after that). Dispatch records
/// the outcome (`ok`, nack code, `queue_full`) into `ws_outcome` and fills
/// in `room` when the transport could not resolve it yet.
pub fn ws_message_span(msg_type: &str, room: Option<&str>) -> tracing::Span {
    if let Some(room) = room {
        tracing::info_span!(
            "ws.inbound",
            sentry.name = %format!("ws {msg_type}"),
            sentry.op = "ws.server",
            ws_message_type = %msg_type,
            room = %room,
            ws_outcome = tracing::field::Empty,
            ws_nack = tracing::field::Empty
        )
    } else {
        tracing::info_span!(
            "ws.inbound",
            sentry.name = %format!("ws {msg_type}"),
            sentry.op = "ws.server",
            ws_message_type = %msg_type,
            room = tracing::field::Empty,
            ws_outcome = tracing::field::Empty,
            ws_nack = tracing::field::Empty
        )
    }
}

/// Record the `room:error` code a message was refused with on the current
/// `ws.inbound` span as `ws_nack`. `ws_outcome` names the handler, so a
/// refusal would otherwise read as the handler's normal outcome.
pub fn record_nack(code: &str) {
    tracing::Span::current().record("ws_nack", code);
}
