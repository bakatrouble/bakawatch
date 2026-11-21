//! Flat C2S playlist queue and write-back commands (T12).
//!
//! Owner or moderator only (§2.4). Queue ops fan out `room:snapshot`;
//! player write-backs stamp item state. Adds, preview, and import live in
//! [`super::c2s_playlist_ingest`].

use serde::{Deserialize, Serialize};

use crate::realtime::playlist_advance::AdvanceReason;

use super::opt_string_lenient;

pub use super::c2s_playlist_cmd::{PlaylistCommand, decode_playlist_command};

/// Point `currentIndex` at `index` (bounds-checked).
///
/// Rejected since SYNC-144: the playlist is a queue and row clicks must
/// never switch the playing item. The server answers `room:error` /
/// `selection_locked`; use `playlist:advance` to move the playing item.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "playlist:select"
pub struct PlaylistSelectMessage {
    /// Message name, fixed to `playlist:select`.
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
    /// 0-based playlist position. The select op is rejected with
    /// `selection_locked` without reading the position, so an absent index
    /// defaults (the old handler never touched the payload either).
    #[serde(default)]
    pub index: u64,
}

/// Advance the queue past its current item (SYNC-144/145/146).
///
/// Applies only when `itemId` is the current item's id (duplicates and
/// stale reports are no-ops); the last item is never removed. `reason` is
/// `skip` (the skip button, owner/moderator only) or `ended` (a viewer's
/// end-of-media report, accepted from any joined member and deduped by id).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "playlist:advance"
pub struct PlaylistAdvanceMessage {
    /// Message name, fixed to `playlist:advance`.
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
    /// Id of the item expected to be current.
    pub item_id: String,
    /// `skip` or `ended`. Serde enforces the spelling; anything else nacks
    /// `invalid_payload` like the old `reason` read did.
    pub reason: AdvanceReason,
}

/// Move the item at `from` to `to`, tracking the current item by id.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "playlist:reorder"
pub struct PlaylistReorderMessage {
    /// Message name, fixed to `playlist:reorder`.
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
    /// 0-based position to move from.
    pub from: u64,
    /// 0-based position to move to.
    pub to: u64,
}

/// Rename an item by id (blank names rejected).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "playlist:rename"
pub struct PlaylistRenameMessage {
    /// Message name, fixed to `playlist:rename`.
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
    /// Item id to rename.
    pub item_id: String,
    /// New display name.
    pub name: String,
}

/// Remove an item by id, keeping `currentIndex` valid.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "playlist:remove"
pub struct PlaylistRemoveMessage {
    /// Message name, fixed to `playlist:remove`.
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
    /// Item id to remove.
    pub item_id: String,
}

/// Reset an item to `resolving` so the caller re-runs the resolver.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "playlist:retry"
pub struct PlaylistRetryMessage {
    /// Message name, fixed to `playlist:retry`.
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
    /// Item id to reset.
    pub item_id: String,
}

/// Player write-back: record a playback error message for an item.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "playlist:item:error"
pub struct PlaylistItemErrorMessage {
    /// Message name, fixed to `playlist:item:error`.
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
    /// Item id the error belongs to.
    pub item_id: String,
    /// Playback error message.
    pub error: String,
}

/// Player write-back: record the duration for an item.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "playlist:item:duration"
pub struct PlaylistItemDurationMessage {
    /// Message name, fixed to `playlist:item:duration`.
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
    /// Item id the duration belongs to.
    pub item_id: String,
    /// Duration in seconds (preferred wire name).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_seconds: Option<f64>,
    /// Duration in milliseconds (accepted alias).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<f64>,
    /// Duration in seconds (accepted alias).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<f64>,
}

/// Player write-back: set an item's title.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "playlist:item:title"
pub struct PlaylistItemTitleMessage {
    /// Message name, fixed to `playlist:item:title`.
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
    /// Item id to retitle.
    pub item_id: String,
    /// New display title.
    pub title: String,
}
