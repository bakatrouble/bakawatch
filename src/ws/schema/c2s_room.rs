//! Flat C2S room messages: join, delete, and owner-only security ops.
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

/// Owner-only join-password set (§2.4).
///
/// Success persists the hash and fans out `room:snapshot` plus
/// `room:admission:changed` with the new `admissionVersion`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "room:password:set"
pub struct RoomPasswordSetMessage {
    /// Message name, fixed to `room:password:set`.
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
    /// New join password; empty is rejected with `invalid_payload`.
    pub password: String,
}

/// Owner-only join-password clear (§2.4).
///
/// Success persists and fans out `room:snapshot` plus
/// `room:admission:changed` with the new `admissionVersion`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "room:password:clear"
pub struct RoomPasswordClearMessage {
    /// Message name, fixed to `room:password:clear`.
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
}

/// Owner-only default-role set (§2.4).
///
/// `owner` is rejected as a default; success fans out `room:snapshot` plus
/// `room:admission:changed` with the new `admissionVersion`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "room:default-role:set"
pub struct RoomDefaultRoleSetMessage {
    /// Message name, fixed to `room:default-role:set`.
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
    /// Default role for newly joined users (`moderator` or `guest`).
    pub role: Role,
}

/// YouTube IFrame override set (SYNC-115). Owner, or a site admin in any room.
///
/// `true`/`false` pins the room to the IFrame player or the proxy/HLS path;
/// `null` (or an absent field) clears back to the `YOUTUBE_IFRAME_DEFAULT`
/// server setting. Success persists and fans out `room:snapshot` (which
/// carries the effective value) plus `room:admission:changed`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "room:youtube-iframe:set"
pub struct RoomYoutubeIframeSetMessage {
    /// Message name, fixed to `room:youtube-iframe:set`.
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
    /// Pin the room on/off, or clear back to the server default when null.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
}

/// Room display-name set (SYNC-150). Owner or moderator.
///
/// The trimmed `displayName` becomes the room's display name (header and My
/// rooms); an absent, null, or blank value clears back to the slug. Names
/// longer than 64 characters or containing control characters are rejected
/// with `room:error` / `invalid_payload`. Success persists and fans out
/// `room:snapshot` (which carries `displayName`, null when unset) plus
/// `room:admission:changed`. The slug stays the room id, the URL, and the
/// telemetry key; the name never reaches telemetry or logs.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "room:display-name:set"
pub struct RoomDisplayNameSetMessage {
    /// Message name, fixed to `room:display-name:set`.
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
    /// New display name; absent, null, or blank clears back to the slug.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
}

/// Room slug upgrade (SYNC-161). Only the signed-in room owner.
///
/// The trimmed `slug` is validated with the custom-slug rules and must be
/// free (case-insensitive); a taken slug nacks `room:error` / `slug_taken`
/// with nothing changed, an invalid one `slug_invalid`. Anonymous owners
/// and non-owners nack `unauthorized`. Success moves the room to the new
/// slug, marks it permanent (the old slug stops resolving), and fans out
/// `room:snapshot` (carrying the new `roomId`) plus
/// `room:admission:changed`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "room:slug:set"
pub struct RoomSlugSetMessage {
    /// Message name, fixed to `room:slug:set`.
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
    /// New custom slug for the room.
    pub slug: String,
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
