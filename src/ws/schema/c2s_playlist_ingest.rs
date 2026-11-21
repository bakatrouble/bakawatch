//! Flat C2S playlist ingest: preview (T23).
//!
//! Owner or moderator only (§2.4, §2.9). Preview answers
//! `playlist:preview:result` on the sender's socket only. Adds and import
//! moved to REST (`src/rest/playlist.rs`); their reducers live in
//! [`crate::realtime::playlist_cmd`], [`crate::realtime::playlist_local`],
//! and [`crate::realtime::playlist_import`].

use serde::{Deserialize, Serialize};

use super::opt_string_lenient;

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
