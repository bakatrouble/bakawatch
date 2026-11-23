//! Media schemas.

use serde::{Deserialize, Serialize};

use crate::shared::PlaybackMode;

// Media-check endpoint DTOs (`POST /api/media/check`).

/// Max media-check URL length in bytes (raw input, before normalization).
/// Bounds the buffer the handler parses and echoes back.
pub const MEDIA_CHECK_URL_MAX_BYTES: usize = 2048;

/// Success body: camelCase renames produce the established `check` field names.
/// @openapi
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckSuccess {
    pub playable: bool,
    pub url: String,
    pub title: String,
    pub playback_mode: PlaybackMode,
    pub duration_seconds: Option<u64>,
    pub is_live: bool,
    pub native: bool,
    pub stream_count: usize,
    pub message: &'static str,
}

/// Failure body: camelCase renames produce the established `check` field names.
/// @openapi
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckFailure {
    pub playable: bool,
    pub url: String,
    pub title: String,
    pub failure_reason: &'static str,
    pub message: String,
}

#[derive(serde::Deserialize)]
pub struct MediaCheckBody {
    pub url: Option<String>,
}

// HLS endpoint query DTOs (`GET /api/media/local/{id}/hls*`).

/// `?vt=&uid=` query (both required; missing answers 403 like a bad token).
/// @openapi
#[derive(Debug, Deserialize)]
pub struct HlsQuery {
    pub vt: Option<String>,
    pub uid: Option<String>,
}

// Local-range endpoint query DTOs (`GET/HEAD /api/media/local/{id}`).

/// `?vt=&uid=` query (both required; missing answers 403 like a bad token).
/// @openapi
#[derive(Debug, Deserialize)]
pub struct LocalQuery {
    pub vt: Option<String>,
    pub uid: Option<String>,
}
