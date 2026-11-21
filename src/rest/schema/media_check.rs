//! Media-check endpoint DTOs (`POST /api/media/check`).

use serde::Serialize;

use crate::media::resolve::PlaybackMode;

/// `POST /api/media/check` request body: the URL to probe.
/// (Schema-only: the handler parses the raw body itself.)
/// @openapi
#[allow(dead_code)]
#[derive(Debug, serde::Deserialize)]
pub(crate) struct MediaCheckRequest {
    /// URL (or bare host, upgraded to `https://`) to check for playability.
    pub url: String,
}

/// Max media-check URL length in bytes (raw input, before normalization).
/// Bounds the buffer the handler parses and echoes back.
pub const MEDIA_CHECK_URL_MAX_BYTES: usize = 2048;

/// Success body: camelCase renames produce the established `check` field names.
/// @openapi
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CheckSuccess {
    pub(crate) playable: bool,
    pub(crate) url: String,
    pub(crate) title: String,
    pub(crate) playback_mode: PlaybackMode,
    pub(crate) duration_seconds: Option<u64>,
    pub(crate) is_live: bool,
    pub(crate) native: bool,
    pub(crate) stream_count: usize,
    pub(crate) message: &'static str,
}

/// Failure body: camelCase renames produce the established `check` field names.
/// @openapi
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CheckFailure {
    pub(crate) playable: bool,
    pub(crate) url: String,
    pub(crate) title: String,
    pub(crate) failure_reason: &'static str,
    pub(crate) message: String,
}
