//! Health and readiness bodies for `GET /api/health` and `GET /api/ready`.

use serde::Serialize;
use serde_json::Value;

use super::rate_limit::RateLimitSnapshot;

/// `YtDlpMetrics` with camelCase keys for the health body. (The metrics
/// struct itself keeps snake_case; the rename lives here so the T16-owned
/// module is untouched.)
/// @openapi
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct YtDlpMetricsBody {
    /// `VideoFetched` events seen since process start.
    pub video_fetched: u64,
    /// `VideoFetchFailed` events seen since process start.
    pub video_fetch_failed: u64,
    /// `FormatSelected` events seen since process start.
    pub formats_selected: u64,
    /// `PostProcessStarted` events seen since process start.
    pub postprocess_started: u64,
    /// `PostProcessCompleted` events seen since process start.
    pub postprocess_completed: u64,
    /// `PostProcessFailed` events seen since process start.
    pub postprocess_failed: u64,
}

/// The `ytDlp` block of the health body: hook counters plus the crate
/// statistics snapshot (`null` when no yt-dlp handle is attached).
/// @openapi
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HealthYtDlp {
    /// Hook-counter snapshot with camelCase keys.
    pub metrics: YtDlpMetricsBody,
    /// Crate statistics snapshot, or `null` with no handle attached.
    pub statistics: Value,
}

/// `GET /api/health` response body.
/// @openapi
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HealthResponse {
    /// `true` when the process is up and Valkey answers `PING`.
    pub ok: bool,
    /// `"up"` or `"down"`.
    pub valkey: String,
    /// Whether the server is draining.
    pub draining: bool,
    /// yt-dlp hook counters and statistics snapshot.
    #[serde(rename = "ytDlp")]
    pub ytdlp: HealthYtDlp,
    /// Per-limit 429 rejection counters.
    #[serde(rename = "rateLimit")]
    pub rate_limit: RateLimitSnapshot,
}

/// `GET /api/ready` response body.
/// @openapi
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReadyResponse {
    /// `true` when ready to serve traffic.
    pub ok: bool,
    /// `true` when ready to serve traffic (same as `ok`).
    pub ready: bool,
    /// Whether the server is draining.
    pub draining: bool,
    /// `"up"` or `"down"`.
    pub valkey: String,
}
