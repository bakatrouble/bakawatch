//! Playlist REST DTOs (`POST/PATCH/DELETE /api/rooms/{id}/playlist/...`).
//!
//! Every mutating body carries the optional anonymous `userId + userSecret`
//! pair, exactly like [`super::rooms::DeleteRequest`]: logged-in callers use
//! the session cookie and omit the pair, anonymous callers attach the
//! browser-kept pair. Success bodies reuse the existing wire shapes: the
//! updated playlist projection for mutations, the created item for adds, and
//! the per-entry import outcome for imports.

use serde::{Deserialize, Serialize};

use crate::realtime::state::PlaylistItem;
use crate::ws::schema::s2c_media::{AddedItemView, EntryIssueView};

/// `POST /api/rooms/{id}/playlist/items` JSON body: queue a remote URL.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct AddUrlRequest {
    /// Remote media URL (SSRF-gated, room limit enforced).
    pub url: String,
    /// Display name; defaults to the URL when absent.
    #[serde(default)]
    pub name: Option<String>,
    /// Anonymous caller id (ignored when a session is present).
    #[serde(default)]
    pub user_id: Option<String>,
    /// Anonymous caller secret (ignored when a session is present).
    #[serde(default)]
    pub user_secret: Option<String>,
}

/// `POST /api/rooms/{id}/playlist/items/local` JSON body: queue a
/// provider-held local file previously announced with `local-media:ready`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct AddLocalRequest {
    /// Provider's local media id (uuid).
    pub local_media_id: String,
    /// Sanitized display title.
    pub name: String,
    /// Provider-declared MIME type.
    pub mime_type: String,
    /// File size in bytes, `1..=MAX_SIZE_BYTES`.
    pub size_bytes: u64,
    /// Early duration probe in seconds, when known.
    #[serde(default)]
    pub duration_seconds: Option<f64>,
    /// Anonymous caller id (ignored when a session is present).
    #[serde(default)]
    pub user_id: Option<String>,
    /// Anonymous caller secret (ignored when a session is present).
    #[serde(default)]
    pub user_secret: Option<String>,
}

/// `PATCH /api/rooms/{id}/playlist/items/{itemId}` JSON body: rename an item.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct RenameRequest {
    /// New display name (blank names rejected).
    pub name: String,
    /// Anonymous caller id (ignored when a session is present).
    #[serde(default)]
    pub user_id: Option<String>,
    /// Anonymous caller secret (ignored when a session is present).
    #[serde(default)]
    pub user_secret: Option<String>,
}

/// `POST /api/rooms/{id}/playlist/items/{itemId}/move` JSON body: move an
/// item within the playlist. The item's own id is the move source; only the
/// destination index travels in the body.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct MoveRequest {
    /// 0-based position to move the item to.
    pub to_index: u64,
    /// Anonymous caller id (ignored when a session is present).
    #[serde(default)]
    pub user_id: Option<String>,
    /// Anonymous caller secret (ignored when a session is present).
    #[serde(default)]
    pub user_secret: Option<String>,
}

/// `POST /api/rooms/{id}/playlist/import` JSON body: import preview entries
/// into the playlist.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct ImportRequest {
    /// Preview id from an earlier `playlist:preview` round-trip.
    pub preview_id: String,
    /// Entry ids to import, in request order.
    pub entry_ids: Vec<String>,
    /// Anonymous caller id (ignored when a session is present).
    #[serde(default)]
    pub user_id: Option<String>,
    /// Anonymous caller secret (ignored when a session is present).
    #[serde(default)]
    pub user_secret: Option<String>,
}

/// Bodies that only carry the anonymous pair: `DELETE .../items/{itemId}`
/// and `POST .../items/{itemId}/retry` have no other fields.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct PlaylistAuthBody {
    /// Anonymous caller id (ignored when a session is present).
    #[serde(default)]
    pub user_id: Option<String>,
    /// Anonymous caller secret (ignored when a session is present).
    #[serde(default)]
    pub user_secret: Option<String>,
}

/// Success body for playlist mutations: the updated playlist projection.
/// Field-for-field the playlist slice of `room:snapshot`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct PlaylistStateResponse {
    /// Room slug.
    pub room_id: String,
    /// Playlist items in order.
    pub playlist: Vec<PlaylistItem>,
    /// 0-based index of the playing item.
    pub current_index: usize,
    /// Revision bumped by every mutation.
    pub structural_revision: u64,
}

/// Success body for `POST .../playlist/import`: the per-entry outcome, the
/// same shape as the `playlist:import:result` socket event minus its `type`
/// envelope.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct ImportResponse {
    /// Entries that became playlist items, in request order.
    pub added: Vec<AddedItemView>,
    /// Entries not added without an error.
    pub skipped: Vec<EntryIssueView>,
    /// Entries not added because of an error.
    pub failed: Vec<EntryIssueView>,
}
