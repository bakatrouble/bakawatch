//! Room lifecycle notices: deletion, rename, and kick.

use serde::{Deserialize, Serialize};

/// `room:deleted` payload: the deleted room id.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct RoomDeletedPayload {
    /// Deleted room id.
    pub room_id: String,
}

/// The room is gone (T25).
///
/// Fanned out to every socket in the room; the transport then closes member
/// sockets, so clients display this and stop sending.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "room:deleted"
pub struct RoomDeletedMessage {
    /// Message name, fixed to `room:deleted`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Deleted room id.
    pub room_id: String,
    /// `{roomId}` echo.
    pub payload: RoomDeletedPayload,
}

impl RoomDeletedMessage {
    /// Wire name of this message.
    pub const TYPE: &'static str = "room:deleted";

    /// Build the room-gone notice for `room_id`.
    #[must_use]
    pub fn new(room_id: &str) -> Self {
        Self {
            msg_type: Self::TYPE.to_owned(),
            room_id: room_id.to_owned(),
            payload: RoomDeletedPayload {
                room_id: room_id.to_owned(),
            },
        }
    }
}

/// `room:renamed` payload: the old room id and the slug the room moved to.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct RoomRenamedPayload {
    /// Room id before the rename (the socket's old slug).
    pub room_id: String,
    /// Room id after the rename: the slug to re-join.
    pub next_room_id: String,
}

/// The room moved to a new slug (owner rename).
///
/// Fanned out on the old slug's channel, so every socket still joined to the
/// old slug hears it. Clients re-join `nextRoomId` and update their URL; the
/// old slug is dead from this point on.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "room:renamed"
pub struct RoomRenamedMessage {
    /// Message name, fixed to `room:renamed`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Room id before the rename (the channel the event travels on).
    pub room_id: String,
    /// `{roomId, nextRoomId}`.
    pub payload: RoomRenamedPayload,
}

impl RoomRenamedMessage {
    /// Wire name of this message.
    pub const TYPE: &'static str = "room:renamed";

    /// Build the move notice from `old_room_id` to `next_room_id`.
    #[must_use]
    pub fn new(old_room_id: &str, next_room_id: &str) -> Self {
        Self {
            msg_type: Self::TYPE.to_owned(),
            room_id: old_room_id.to_owned(),
            payload: RoomRenamedPayload {
                room_id: old_room_id.to_owned(),
                next_room_id: next_room_id.to_owned(),
            },
        }
    }
}

/// `room:kicked` payload: the room the socket was removed from.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct RoomKickedPayload {
    /// Room the socket was removed from.
    pub room_id: String,
}

/// The socket was removed from the room by a moderator or the owner.
///
/// Sent only to the removed user's sockets in the room. The socket leaves
/// the room (the transport drops its membership); the client shows the
/// notice and leaves the room page. The user may rejoin at once.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "room:kicked"
pub struct RoomKickedMessage {
    /// Message name, fixed to `room:kicked`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Room the socket was removed from.
    pub room_id: String,
    /// `{roomId}` echo.
    pub payload: RoomKickedPayload,
}

impl RoomKickedMessage {
    /// Wire name of this message.
    pub const TYPE: &'static str = "room:kicked";

    /// Build the removal notice for `room_id`.
    #[must_use]
    pub fn new(room_id: &str) -> Self {
        Self {
            msg_type: Self::TYPE.to_owned(),
            room_id: room_id.to_owned(),
            payload: RoomKickedPayload {
                room_id: room_id.to_owned(),
            },
        }
    }
}
