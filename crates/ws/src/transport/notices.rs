//! Targeted notices that change what one socket may see or do.
//!
//! The REST moderation paths fan out notices addressed to one user's sockets
//! in a room. Before such a notice is forwarded, the socket applies it:
//! `room:kicked` drops the room from the socket's membership (so no further
//! room events reach it), and `session:capabilities` refreshes the socket's
//! role, which the server-side gate reads for every later command.

use serde_json::Value;

use bakawatch_realtime::hub::rooms::RoomRegistry;
use bakawatch_schema::shared::{FanoutEvent, SessionCapabilitiesMessage};

use crate::inbound::SocketState;

/// Apply a targeted notice to `sock` before it is forwarded.
///
/// Room-wide events and events with no target are left alone.
pub(super) async fn apply_targeted_notice(
    event: &FanoutEvent,
    sock: &mut SocketState,
    registry: &RoomRegistry,
) {
    let (Some(room), Some(_)) = (event.room_id.as_deref(), event.target_user_id.as_deref()) else {
        return;
    };
    match event.value.get("type").and_then(Value::as_str) {
        Some("room:kicked") => {
            sock.rooms.remove(room);
            registry.leave(room, sock.id).await;
        }
        Some("session:capabilities") => {
            if let Ok(capabilities) =
                serde_json::from_value::<SessionCapabilitiesMessage>(event.value.clone())
            {
                sock.role = capabilities.payload.role;
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bakawatch_realtime::hub::rooms::RoomRegistry;
    use bakawatch_schema::room::Role;
    use bakawatch_schema::shared::{RoomKickedMessage, SessionCapabilitiesMessage};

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
}
