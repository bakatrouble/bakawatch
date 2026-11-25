use bakawatch_realtime::hub::rooms::RoomRegistry;
use bakawatch_schema::room::Role;
use bakawatch_schema::shared::FanoutEvent;
use bakawatch_schema::shared::{RoomKickedMessage, SessionCapabilitiesMessage};
use bakawatch_ws::inbound::SocketState;
use bakawatch_ws::transport::notices::*;
use serde_json::Value;

fn targeted(room: &str, user: &str, value: Value) -> FanoutEvent {
    FanoutEvent::room_target(room, user, value)
}

#[tokio::test]
async fn kicked_notice_drops_the_room_from_the_socket_and_the_registry() {
    let registry = RoomRegistry::default();
    let mut sock = SocketState::new(7);
    sock.user_id = Some("guest-1".to_owned());
    sock.rooms.insert("room-1".to_owned());
    sock.rooms.insert("room-2".to_owned());
    registry.join("room-1", 7, Some("guest-1")).await;

    let notice = targeted(
        "room-1",
        "guest-1",
        serde_json::to_value(RoomKickedMessage::new("room-1")).expect("json"),
    );
    apply_targeted_notice(&notice, &mut sock, &registry).await;

    assert!(!sock.rooms.contains("room-1"));
    assert!(sock.rooms.contains("room-2"), "other rooms stay joined");
    assert!(registry.is_empty("room-1").await);
}

#[tokio::test]
async fn capabilities_notice_updates_the_gate_role() {
    let registry = RoomRegistry::default();
    let mut sock = SocketState::new(8);
    sock.user_id = Some("guest-1".to_owned());
    sock.rooms.insert("room-1".to_owned());
    assert_eq!(sock.role, Role::Guest);

    let notice = targeted(
        "room-1",
        "guest-1",
        serde_json::to_value(SessionCapabilitiesMessage::new(
            "room-1",
            "guest-1",
            Role::Moderator,
            None,
        ))
        .expect("json"),
    );
    apply_targeted_notice(&notice, &mut sock, &registry).await;

    assert_eq!(sock.role, Role::Moderator);
    assert!(sock.rooms.contains("room-1"));
}

#[tokio::test]
async fn room_wide_events_leave_the_socket_alone() {
    let registry = RoomRegistry::default();
    let mut sock = SocketState::new(9);
    sock.rooms.insert("room-1".to_owned());
    let broadcast = FanoutEvent::room(
        "room-1",
        serde_json::json!({ "type": "room:kicked", "payload": { "roomId": "room-1" } }),
    );
    apply_targeted_notice(&broadcast, &mut sock, &registry).await;
    assert!(sock.rooms.contains("room-1"));
}
