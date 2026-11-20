//! Flat C2S playlist commands (T12), preview (T23), and import (T24).
//!
//! Owner or moderator only (§2.4, §2.9). Commands fan out `room:snapshot`;
//! preview answers `playlist:preview:result` and import answers
//! `playlist:import:result` on the sender's socket only.

use serde::{Deserialize, Serialize};

/// Add a remote URL as a `resolving` item (T12 + T19 resolver).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "playlist:add:url"
pub struct PlaylistAddUrlMessage {
    /// Message name, fixed to `playlist:add:url`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Client-supplied id used for `requestId` dedupe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    /// Sender identity, when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_user_id: Option<String>,
    /// Room id; falls back to the socket's joined room when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room_id: Option<String>,
    /// Remote media URL (SSRF-gated, room limit enforced).
    pub url: String,
    /// Display name; defaults to the URL when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Add a provider-held local file as a `resolving` item (G04).
///
/// The item stays `resolving` until the provider publishes
/// `local-media:ready` for the same `localMediaId`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "playlist:add:local"
pub struct PlaylistAddLocalMessage {
    /// Message name, fixed to `playlist:add:local`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Client-supplied id used for `requestId` dedupe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    /// Sender identity, when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_user_id: Option<String>,
    /// Room id; falls back to the socket's joined room when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room_id: Option<String>,
    /// Provider's local media id (uuid).
    pub local_media_id: String,
    /// Sanitized display title.
    pub name: String,
    /// Provider-declared MIME type.
    pub mime_type: String,
    /// File size in bytes, `1..=MAX_SIZE_BYTES`.
    pub size_bytes: u64,
    /// Early duration probe in seconds, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_seconds: Option<f64>,
}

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
    /// Room id; falls back to the socket's joined room when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room_id: Option<String>,
    /// 0-based playlist position.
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
    /// Room id; falls back to the socket's joined room when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room_id: Option<String>,
    /// Id of the item expected to be current.
    pub item_id: String,
    /// `skip` or `ended`.
    pub reason: String,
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
    /// Room id; falls back to the socket's joined room when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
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
    /// Room id; falls back to the socket's joined room when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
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
    /// Room id; falls back to the socket's joined room when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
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
    /// Room id; falls back to the socket's joined room when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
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
    /// Room id; falls back to the socket's joined room when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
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
    /// Room id; falls back to the socket's joined room when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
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
    /// Room id; falls back to the socket's joined room when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room_id: Option<String>,
    /// Item id to retitle.
    pub item_id: String,
    /// New display title.
    pub title: String,
}

/// SSRF-gated flat playlist enumeration (T23, 30/min per room+user).
///
/// The record is stored under `playlist:preview:{previewId}` (TTL 900 s) and
/// answered with `playlist:preview:result` on the sender's socket.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "playlist:preview"
pub struct PlaylistPreviewMessage {
    /// Message name, fixed to `playlist:preview`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Client-supplied id used for `requestId` dedupe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    /// Sender identity, when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_user_id: Option<String>,
    /// Room id; falls back to the socket's joined room when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room_id: Option<String>,
    /// Playlist URL to enumerate.
    pub url: String,
}

/// Import preview entries into the playlist (T24).
///
/// Answers `playlist:import:result` on the sender's socket and fans out
/// `room:snapshot`. Missing previews nack `preview_not_found`; cross-room or
/// cross-caller use nacks `unauthorized`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "playlist:import"
pub struct PlaylistImportMessage {
    /// Message name, fixed to `playlist:import`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Client-supplied id used for `requestId` dedupe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    /// Sender identity, when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_user_id: Option<String>,
    /// Room id; falls back to the socket's joined room when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room_id: Option<String>,
    /// Preview id from `playlist:preview:result`.
    pub preview_id: String,
    /// Entry ids to import, in request order.
    pub entry_ids: Vec<String>,
}
