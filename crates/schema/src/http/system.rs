//! System schemas.

use serde::{Deserialize, Serialize};
use serde_json::Value;

// Typed mirrors of the RFC 9457 problem bodies the server really sends.
//
// The builders in `bakawatch_api::routes::transport::problem` emit exactly this shape
// (`Content-Type: application/problem+json`):
//
// - `type`: `bakawatch:problem:<code>` (the stable code)
// - `title`: the status reason phrase
// - `status`: the numeric status
// - `detail`: the handler message, omitted when absent
// - `error`: the same stable code
// - `rooms`: only on the owned-rooms `400` of `DELETE /api/account`
//
// One [`ProblemBody`] covers every error response: `rooms` is present only
// on the owned-rooms refusal, absent elsewhere. oas-forge `@problem` emits
// a fixed `ProblemDetails` schema without `error` (and `rooms`), which
// would under-document the contract the web relies on (it matches the full
// `type` value and shows `title`/`status`), so error responses use
// `@return STATUS: $ProblemBody application/problem+json` instead.

/// Every error response body. `detail` and `rooms` are omitted when absent;
/// `rooms` carries the owned room ids only on the owned-rooms `400` of
/// `DELETE /api/account` (sorted, always present there).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
/// @openapi
pub struct ProblemBody {
    /// The `bakawatch:problem:<code>` URN.
    #[serde(rename = "type")]
    pub ty: String,
    /// The status reason phrase.
    pub title: String,
    /// The numeric status.
    pub status: u16,
    /// The handler message, omitted when the handler has none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// The stable code, same as the URN suffix.
    pub error: String,
    /// Owned room ids; present only on the owned-rooms `400`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rooms: Option<Vec<String>>,
}

// `rateLimit` body fragment: per-limit 429 rejection counters.

/// Rejection count for one limit name: `{rejected: n}`.
/// @openapi
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct LimitRejections {
    /// 429s counted for the limit.
    pub rejected: u64,
}

/// Per-limit rejection counts under `rateLimit.limits`, keyed by limit
/// name. All four names are always present so the shape is stable.
/// @openapi
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct RateLimitLimits {
    /// `GET/HEAD /api/media/proxy/[token]` per-IP rejections.
    pub proxy_ip: LimitRejections,
    /// `GET/HEAD /api/media/proxy/[token]` per-token rejections.
    pub proxy_token: LimitRejections,
    /// `POST /api/media/check` rejections.
    pub media_check: LimitRejections,
    /// Playlist-preview rejections (no route wires it yet).
    pub playlist_preview: LimitRejections,
}

/// `rateLimit` body fragment: `{limits: {name: {rejected: n}}}`. All four
/// names are always present so the shape is stable.
/// @openapi
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct RateLimitSnapshot {
    /// Per-limit rejection counts.
    pub limits: RateLimitLimits,
}

// Health and readiness bodies for `GET /api/health` and `GET /api/ready`.
/// yt-dlp hook counters: `ytDlp.metrics`. Counts since process start.
/// @openapi
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct YtDlpMetrics {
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
    /// Hook-counter snapshot.
    pub metrics: YtDlpMetrics,
    /// The yt-dlp crate's own `GlobalSnapshot` serialization, or `null`
    /// with no handle attached. Its shape belongs to the crate, not to this
    /// schema, so it stays a free-form object here.
    pub statistics: Option<Value>,
}

/// `GET /api/health` response body.
/// @openapi
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HealthResponse {
    /// `true` when the process is up and Valkey answers `PING`.
    pub ok: bool,
    /// Valkey reachability.
    pub valkey: ValkeyStatus,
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
    /// Valkey reachability.
    pub valkey: ValkeyStatus,
}

/// `GET /api/version` response body: the git revision the server runs.
/// @openapi
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VersionResponse {
    /// Git revision of the running build, from the `BAKAWATCH_GIT_SHA`
    /// environment variable; `unknown` when it is unset.
    pub revision: String,
}

/// `GET /api/telemetry` response body: what the browser needs to report to
/// Sentry. `dsn` is `null` when browser telemetry is off.
/// @openapi
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TelemetryResponse {
    /// Public DSN of the browser Sentry project; `null` when telemetry is off.
    pub dsn: Option<String>,
    /// Same-origin path the browser posts its envelopes to (the Sentry
    /// `tunnel` option); `null` when telemetry is off.
    pub tunnel: Option<String>,
    /// Sentry `environment` tag.
    pub environment: String,
    /// Git revision of the running build, the Sentry `release`; `null` when
    /// the revision is unknown.
    pub release: Option<String>,
    /// Share of transactions sent, 0 to 1.
    pub traces_sample_rate: f32,
    /// Share of sessions recorded as a replay, 0 to 1.
    pub replays_session_sample_rate: f32,
    /// Share of the other sessions whose replay is kept when an error happens,
    /// 0 to 1.
    pub replays_on_error_sample_rate: f32,
}

/// Valkey reachability as the health and readiness answers report it.
/// @openapi
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ValkeyStatus {
    /// Valkey answers `PING`.
    Up,
    /// Valkey does not answer `PING`.
    Down,
}

impl ValkeyStatus {
    /// Status for a reachability check.
    #[must_use]
    pub const fn of(up: bool) -> Self {
        if up { Self::Up } else { Self::Down }
    }
}
