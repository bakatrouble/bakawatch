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
