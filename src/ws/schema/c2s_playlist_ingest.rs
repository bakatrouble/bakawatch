//! Flat C2S playlist ingest: add, preview, and import (T12/T23/T24).
//!
//! Owner or moderator only (§2.4, §2.9). Adds fan out `room:snapshot`;
//! preview answers `playlist:preview:result` and import answers
//! `playlist:import:result` on the sender's socket only.

use serde::{Deserialize, Serialize};

use super::opt_string_lenient;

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
    /// Room id; falls back to the socket's joined room when absent. A
    /// wrongly typed value reads as absent (the room lookup ignores it),
    /// like the old field reads did.
    #[serde(
        default,
        deserialize_with = "opt_string_lenient",
        skip_serializing_if = "Option::is_none"
    )]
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
    /// Room id; falls back to the socket's joined room when absent. A
    /// wrongly typed value reads as absent (the room lookup ignores it),
    /// like the old field reads did.
    #[serde(
        default,
        deserialize_with = "opt_string_lenient",
        skip_serializing_if = "Option::is_none"
    )]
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
    /// Room id; falls back to the socket's joined room when absent. A
    /// wrongly typed value reads as absent (the room lookup ignores it),
    /// like the old field reads did.
    #[serde(
        default,
        deserialize_with = "opt_string_lenient",
        skip_serializing_if = "Option::is_none"
    )]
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
    /// Room id; falls back to the socket's joined room when absent. A
    /// wrongly typed value reads as absent (the room lookup ignores it),
    /// like the old field reads did.
    #[serde(
        default,
        deserialize_with = "opt_string_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub room_id: Option<String>,
    /// Preview id from `playlist:preview:result`.
    pub preview_id: String,
    /// Entry ids to import, in request order.
    pub entry_ids: Vec<String>,
}
