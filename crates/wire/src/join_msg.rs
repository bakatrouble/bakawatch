//! Flat C2S room messages: join and delete.
//!
//! Pure serde join/delete types with no transport dependency.

use serde::{Deserialize, Serialize};

use crate::envelope::{Envelope, opt_string_lenient};

/// Session kind from `room:join`. Defaults to `room`.
/// @openapi
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionKind {
    #[default]
    Room,
    Player,
    Control,
    Embed,
}

/// Client-to-server room join / room creation request.
///
/// A new `roomId` performs room creation. Anonymous sockets send
/// `userId` + `userSecret`; logged-in session-cookie users omit both.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "room:join"
pub struct RoomJoinMessage {
    /// Message name, fixed to `room:join`.
    #[serde(rename = "type", default)]
    pub msg_type: String,
    /// Shared envelope (`requestId`, `roomId`, `sourceUserId`).
    #[serde(flatten)]
    pub envelope: Envelope,
    /// Anonymous identity handle; absent for session-cookie users.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_id: Option<String>,
    /// Anonymous identity secret (server stores only a hash).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_secret: Option<String>,
    /// Room join password, when the room has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub join_password: Option<String>,
    /// Display name for anonymous users.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    /// Avatar style key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar_style: Option<String>,
    /// Surface joining.
    #[serde(default)]
    pub session_kind: SessionKind,
    /// Seed media URL for new rooms (stripped after join).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initial_media_url: Option<String>,
}

/// Owner-only room deletion over WS (T25).
///
/// The caller proves ownership from the last `room:join`; success fans out
/// `room:deleted` and the transport closes member sockets.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "room:delete"
pub struct RoomDeleteMessage {
    /// Message name, fixed to `room:delete`.
    #[serde(rename = "type", default)]
    pub msg_type: String,
    /// Shared envelope (`requestId`, `roomId`, `sourceUserId`).
    #[serde(flatten)]
    pub envelope: Envelope,
    /// Deletion confirmation; a mismatch nacks `room:error` / `confirm_mismatch`.
    /// A wrongly typed value reads as absent (then mismatches).
    #[serde(
        default,
        deserialize_with = "opt_string_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub confirm: Option<String>,
}
