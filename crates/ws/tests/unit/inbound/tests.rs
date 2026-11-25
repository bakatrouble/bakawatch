use bakawatch_realtime::dispatch::router::error_event;
use bakawatch_schema::ws::ClientMessage;
use bakawatch_ws::inbound::*;
use serde_json::Value;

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
        serde_json::from_value::<ClientMessage>(serde_json::json!({"requestId": "r1"})).is_err()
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
