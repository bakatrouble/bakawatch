//! Helpers shared by the inbound dispatch tests.

use serde_json::Value;
use tokio::sync::broadcast;

use bakawatch_realtime::dispatch::join::SessionKind;
use bakawatch_schema::room::Role;
use bakawatch_schema::shared::FanoutEvent;
use bakawatch_schema::ws::ClientMessage;
use bakawatch_ws::WsState;
use bakawatch_ws::inbound::SocketState;

pub fn owner_sock() -> SocketState {
    let mut sock = SocketState::new(1);
    sock.rooms.insert("room-1".to_owned());
    sock.user_id = Some("owner-1".to_owned());
    sock.session_kind = SessionKind::Room;
    sock.role = Role::Owner;
    sock
}

pub fn envelope(msg_type: &str, fields: Value) -> ClientMessage {
    let mut value = fields;
    value
        .as_object_mut()
        .expect("object fields")
        .insert("type".to_owned(), Value::String(msg_type.to_owned()));
    serde_json::from_value(value).expect("valid test message")
}

pub fn drain(rx: &mut broadcast::Receiver<FanoutEvent>) -> Vec<FanoutEvent> {
    let mut out = Vec::new();
    while let Ok(event) = rx.try_recv() {
        out.push(event);
    }
    out
}

pub fn nack_code(reply: &axum::extract::ws::Message) -> String {
    let text = reply.to_text().expect("text frame");
    let event: Value = serde_json::from_str(text).expect("error event");
    assert_eq!(event["type"], "room:error");
    event["payload"]["code"].as_str().expect("code").to_owned()
}

pub async fn test_state() -> WsState {
    WsState::new(bakawatch_realtime::hub::RoomHub::new(
        bakawatch_store::test_helpers::live_store().await,
    ))
}
