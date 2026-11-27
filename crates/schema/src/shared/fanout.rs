//! The server-to-client event carried on the in-process fan-out. The channel
//! itself lives in `bakawatch-realtime` (`fanout`).

use crate::ws::ServerMessage;

/// Server-to-client event carried on the in-process fan-out channel.
///
/// `room_id` scopes delivery: the transport forwards an event to a socket
/// only when the socket joined that room. `None` broadcasts to every socket
/// (used by tests and floods; room traffic always sets the room).
/// `target_user_id` narrows delivery further to one user's sockets
/// (P2P signaling): non-target sockets skip the event server-side.
#[derive(Clone, Debug)]
pub struct FanoutEvent {
    /// Target room, or `None` for every socket.
    pub room_id: Option<String>,
    /// Target user, or `None` for every socket in the room.
    pub target_user_id: Option<String>,
    /// The typed S2C message.
    pub value: ServerMessage,
}

impl FanoutEvent {
    /// An event for every socket.
    #[must_use]
    pub fn broadcast(value: ServerMessage) -> Self {
        Self {
            room_id: None,
            target_user_id: None,
            value,
        }
    }

    /// An event for the members of `room_id` only.
    #[must_use]
    pub fn room(room_id: &str, value: ServerMessage) -> Self {
        Self {
            room_id: Some(room_id.to_owned()),
            target_user_id: None,
            value,
        }
    }

    /// An event for one user's sockets in `room_id` only (signaling).
    /// Sockets of other users skip it server-side; it never reaches them.
    #[must_use]
    pub fn room_target(room_id: &str, user_id: &str, value: ServerMessage) -> Self {
        Self {
            room_id: Some(room_id.to_owned()),
            target_user_id: Some(user_id.to_owned()),
            value,
        }
    }

    /// Whether this event reaches a socket that joined `rooms` as `user_id`.
    /// Room events reach members only; targeted events reach the target user
    /// only. The transport filters with this predicate.
    #[must_use]
    pub fn delivers_to(
        &self,
        rooms: &std::collections::HashSet<String>,
        user_id: Option<&str>,
    ) -> bool {
        if self
            .room_id
            .as_ref()
            .is_some_and(|room| !rooms.contains(room))
        {
            return false;
        }
        if self
            .target_user_id
            .as_deref()
            .is_some_and(|target| Some(target) != user_id)
        {
            return false;
        }
        true
    }
}

impl FanoutEvent {
    /// True when the event carries the room-deleted notice.
    #[must_use]
    pub fn is_room_deleted(&self) -> bool {
        matches!(self.value, ServerMessage::RoomDeleted(_))
    }
}
