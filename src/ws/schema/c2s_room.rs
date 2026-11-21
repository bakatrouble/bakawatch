//! Flat C2S room messages: join, delete, and participant role updates.
//!
//! `room:join` is never gated; the rest require the owner role (§2.4).

use serde::{Deserialize, Serialize};

use super::opt_string_lenient;
use crate::realtime::dispatch::join::SessionKind;
use crate::realtime::state::Role;

/// Client-to-server room join / room creation request (PLAN §2.3).
///
/// A new `roomId` performs room creation (§2.8). Anonymous sockets send
/// `userId` + `userSecret`; logged-in session-cookie users omit both.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "room:join"
pub struct RoomJoinMessage {
    /// Message name, fixed to `room:join`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Client-supplied id used for `requestId` dedupe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    /// Sender identity, when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_user_id: Option<String>,
    /// Room slug being joined (or claimed); blank means create with a slug.
    /// A wrongly typed value reads as absent (the flow rejects it with the
    /// same code the old strict parse did).
    #[serde(
        default,
        deserialize_with = "opt_string_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub room_id: Option<String>,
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

/// Owner-only room deletion over WS (T25, §2.10).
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
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Client-supplied id used for `requestId` dedupe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    /// Sender identity, when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_user_id: Option<String>,
    /// Room id; falls back to the socket's joined room when absent. A
    /// wrongly typed value reads as absent (the room lookup ignores it),
    /// like the old field reads did.
    #[serde(
        default,
        deserialize_with = "opt_string_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub room_id: Option<String>,
    /// Deletion confirmation; a mismatch nacks `room:error` / `confirm_mismatch`.
    /// A wrongly typed value reads as absent (then mismatches), like the old
    /// `confirm` read did.
    #[serde(
        default,
        deserialize_with = "opt_string_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub confirm: Option<String>,
}

/// Owner-only participant role change (§2.4).
///
/// Success persists the new role on the participant entry and fans out
/// `room:snapshot` (which carries the participants map) plus
/// `room:admission:changed` with the current `admissionVersion`. A missing or
/// blank `userId`, or an unknown `role` value, nacks `room:error` /
/// `invalid_payload`; a target that is not a participant nacks
/// `target_not_in_room`; the owner's own entry cannot change and nacks
/// `cannot_change_owner`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "participant:role:update"
pub struct ParticipantRoleUpdateMessage {
    /// Message name, fixed to `participant:role:update`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Client-supplied id used for `requestId` dedupe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    /// Sender identity, when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_user_id: Option<String>,
    /// Room id; falls back to the socket's joined room when absent. A
    /// wrongly typed value reads as absent (the room lookup ignores it),
    /// like the old field reads did.
    #[serde(
        default,
        deserialize_with = "opt_string_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub room_id: Option<String>,
    /// User whose role changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_id: Option<String>,
    /// New role for the user.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<Role>,
}
