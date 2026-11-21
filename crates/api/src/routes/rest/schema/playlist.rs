//! Playlist REST DTOs (`POST/PATCH/DELETE /api/rooms/{id}/playlist/...`).
//!
//! Every mutating body nests the optional anonymous [`AnonymousIdentity`]
//! pair as a typed `identity` field: logged-in callers use the session
//! cookie and omit it, anonymous callers attach the browser-kept pair.
//! Success bodies reuse the shared wire shapes: the updated playlist state
//! nests [`RoomStateView`], the created item for adds, and the shared
//! [`ImportOutcome`] for imports.

use serde::{Deserialize, Serialize};

use super::shared::AnonymousIdentity;
use bakasync_ws::ws::schema::s2c::RoomStateView;
use bakasync_ws::ws::schema::s2c_media::ImportOutcome;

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
    /// Anonymous caller identity (ignored when a session is present).
    #[serde(default)]
    pub identity: AnonymousIdentity,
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
    /// Anonymous caller identity (ignored when a session is present).
    #[serde(default)]
    pub identity: AnonymousIdentity,
}

/// `PATCH /api/rooms/{id}/playlist/items/{itemId}` JSON body: rename an item.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct RenameRequest {
    /// New display name (blank names rejected).
    pub name: String,
    /// Anonymous caller identity (ignored when a session is present).
    #[serde(default)]
    pub identity: AnonymousIdentity,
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
    /// Anonymous caller identity (ignored when a session is present).
    #[serde(default)]
    pub identity: AnonymousIdentity,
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
    /// Anonymous caller identity (ignored when a session is present).
    #[serde(default)]
    pub identity: AnonymousIdentity,
}

/// Bodies that only carry the anonymous pair: `DELETE .../items/{itemId}`
/// and `POST .../items/{itemId}/retry` have no other fields.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct PlaylistAuthBody {
    /// Anonymous caller identity (ignored when a session is present).
    #[serde(default)]
    pub identity: AnonymousIdentity,
}

/// Success body for playlist mutations: the room id plus the shared
/// [`RoomStateView`] (playlist, position, structural revision).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct PlaylistStateResponse {
    /// Room slug.
    pub room_id: String,
    /// Shared playlist + position + structural revision slice.
    pub state: RoomStateView,
}

/// Success body for `POST .../playlist/import`: the shared per-entry
/// outcome, the same [`ImportOutcome`] the `playlist:import:result` socket
/// event nests.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct ImportResponse {
    /// Shared per-entry outcome.
    pub outcome: ImportOutcome,
}
