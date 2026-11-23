//! Flat C2S playlist ingest: preview (T23).
//!
//! Owner or moderator only. Preview answers
//! `playlist:preview:result` on the sender's socket only. Adds and import
//! moved to REST (`src/rest/playlist.rs`); their reducers live in
//! [`bakasync_realtime::playlist_cmd`], [`bakasync_realtime::playlist_local`],
//! and [`bakasync_realtime::playlist_import`].

use serde::{Deserialize, Serialize};

use crate::ws::envelope::Envelope;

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
    #[serde(rename = "type", default)]
    pub msg_type: String,
    /// Shared envelope (`requestId`, `roomId`, `sourceUserId`).
    #[serde(flatten)]
    pub envelope: Envelope,
    /// Playlist URL to enumerate.
    pub url: String,
}
