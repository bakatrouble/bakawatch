//! Liveness and readiness probes: `GET /api/health`, `GET /api/ready`
//! (PLAN §2.2).
//!
//! * `/api/health`: liveness. 200 when the process is up and Valkey answers
//!   `PING`, 503 when Valkey is down (the body still carries the metrics).
//!   Shape (all field names camelCase):
//!   `{ok, valkey, draining, ytDlp: {metrics, statistics}, rateLimit: {limits}}`.
//!   `ytDlp.metrics` is our hook-counter snapshot
//!   ([`YtDlpMetrics`], PLAN §9 `hooks`); `ytDlp.statistics` is the crate
//!   `statistics` tracker's `snapshot()` (PLAN §9 `statistics`), or `null`
//!   when no yt-dlp handle is attached.
//! * `/api/ready`: readiness. 503 while draining or when the Valkey `PING`
//!   fails, else 200. Shape: `{ok, ready, draining, valkey: "up" | "down"}`.
//!
//! Rate-limit metrics come from our own per-limit 429 counters (see
//! [`crate::ratelimit::metrics`]): `tower-governor` exposes none. The
//! in-process WS buckets ([`crate::ratelimit::ws::WsRateLimits::key_count`])
//! have no shared instance to read and stay unreported.
//!
//! [`HealthState`] is built from closures so tests can inject a fake Valkey
//! ping, fake yt-dlp metrics, and a canned rate-limit snapshot; production
//! uses [`HealthState::live`] with the real [`Store`], [`WsState`], the
//! shared [`YtDlp`] handle, and the shared
//! [`RateLimitMetrics`](crate::ratelimit::RateLimitMetrics) (attached via
//! [`HealthState::with_rate_metrics`]).

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use axum::{Json, Router, extract::State, http::StatusCode, routing::get};
use serde::Serialize;
use serde_json::Value;

use crate::ratelimit::RateLimitMetrics;
use bakasync_media::ytdlp::{YtDlp, YtDlpMetrics};
use bakasync_store::valkey::Store;
use bakasync_ws::ws::WsState;

/// Boxed Valkey ping future (owned data only, so handlers stay `'static`).
type PingFuture = Pin<Box<dyn Future<Output = bool> + Send + 'static>>;
/// Boxed yt-dlp statistics future (owned data only).
type StatisticsFuture = Pin<Box<dyn Future<Output = Value> + Send + 'static>>;

/// Shared health-probe state: Valkey ping, drain flag, yt-dlp metrics, and
/// the rate-limit rejection snapshot. Clone shares the underlying closures
/// and handles.
#[derive(Clone)]
pub struct HealthState {
    ping_valkey: Arc<dyn Fn() -> PingFuture + Send + Sync>,
    is_draining: Arc<dyn Fn() -> bool + Send + Sync>,
    ytdlp_metrics: Arc<dyn Fn() -> YtDlpMetrics + Send + Sync>,
    ytdlp_statistics: Arc<dyn Fn() -> StatisticsFuture + Send + Sync>,
    rate_limit: Arc<dyn Fn() -> Value + Send + Sync>,
}

impl HealthState {
    /// Production state: pings the real [`Store`] via [`Store::is_healthy`],
    /// reads the drain flag from [`WsState::is_draining`], and reports the
    /// [`YtDlp`] hook counters plus crate statistics snapshot. Either or both
    /// of `store` and `ytdlp` may be `None` while later tickets wire them in:
    /// a missing store reads as Valkey down, a missing handle as zeroed
    /// metrics and a `null` statistics snapshot.
    #[must_use]
    pub fn live(store: Option<&Store>, ws: &WsState, ytdlp: Option<&YtDlp>) -> Self {
        let ping_store = store.cloned();
        let ping_valkey = Arc::new(move || {
            let store = ping_store.clone();
            Box::pin(async move {
                match store {
                    Some(ref store) => store.is_healthy().await,
                    None => false,
                }
            }) as PingFuture
        });
        let drain_ws = WsState::clone(ws);
        let is_draining = Arc::new(move || drain_ws.is_draining());
        let metrics_ytdlp = ytdlp.cloned();
        let ytdlp_metrics = Arc::new(move || {
            metrics_ytdlp
                .clone()
                .map_or_default(|handle| handle.metrics())
        });
        let stats_ytdlp = ytdlp.cloned();
        let ytdlp_statistics = Arc::new(move || {
            let handle = stats_ytdlp.clone();
            Box::pin(async move {
                match handle {
                    Some(ref handle) => serde_json::to_value(handle.statistics().snapshot().await)
                        .unwrap_or(Value::Null),
                    None => Value::Null,
                }
            }) as StatisticsFuture
        });
        // No shared counter yet: all-zero snapshot until
        // [`HealthState::with_rate_metrics`] attaches the real one.
        let uncounted = RateLimitMetrics::new();
        let rate_limit = Arc::new(move || uncounted.snapshot());
        Self {
            ping_valkey,
            is_draining,
            ytdlp_metrics,
            ytdlp_statistics,
            rate_limit,
        }
    }

    /// Attach the shared rate-limit rejection counters (N04): the same
    /// handle the limited routes count into, so `/api/health` reports live
    /// `rateLimit.limits`. Additive: [`HealthState::live`] defaults to an
    /// all-zero snapshot when this is not called.
    #[must_use]
    pub fn with_rate_metrics(self, metrics: RateLimitMetrics) -> Self {
        Self {
            rate_limit: Arc::new(move || metrics.snapshot()),
            ..self
        }
    }

    /// Test state: canned Valkey/drain results, caller-supplied metrics and
    /// statistics JSON.
    #[must_use]
    pub fn fake(valkey_up: bool, draining: bool, metrics: YtDlpMetrics, statistics: Value) -> Self {
        let ping_valkey = Arc::new(move || Box::pin(async move { valkey_up }) as PingFuture);
        let is_draining = Arc::new(move || draining);
        let ytdlp_metrics = Arc::new(move || metrics);
        let ytdlp_statistics = Arc::new(move || {
            let statistics = statistics.clone();
            Box::pin(async move { statistics }) as StatisticsFuture
        });
        let uncounted = RateLimitMetrics::new();
        let rate_limit = Arc::new(move || uncounted.snapshot());
        Self {
            ping_valkey,
            is_draining,
            ytdlp_metrics,
            ytdlp_statistics,
            rate_limit,
        }
    }

    async fn valkey_up(&self) -> bool {
        (self.ping_valkey)().await
    }

    fn draining(&self) -> bool {
        (self.is_draining)()
    }

    fn metrics(&self) -> YtDlpMetrics {
        (self.ytdlp_metrics)()
    }

    async fn statistics(&self) -> Value {
        (self.ytdlp_statistics)().await
    }

    fn rate_limit(&self) -> Value {
        (self.rate_limit)()
    }
}

impl std::fmt::Debug for HealthState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HealthState").finish_non_exhaustive()
    }
}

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
    pub rate_limit: Value,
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

/// `YtDlpMetrics` with camelCase keys for the health body. (The metrics
/// struct itself keeps snake_case; the rename lives here so the T16-owned
/// module is untouched.)
fn metrics_body(metrics: YtDlpMetrics) -> YtDlpMetricsBody {
    YtDlpMetricsBody {
        video_fetched: metrics.video_fetched,
        video_fetch_failed: metrics.video_fetch_failed,
        formats_selected: metrics.formats_selected,
        postprocess_started: metrics.postprocess_started,
        postprocess_completed: metrics.postprocess_completed,
        postprocess_failed: metrics.postprocess_failed,
    }
}

/// Liveness probe.
/// `200` when the process is up and Valkey answers `PING`, `503` when
/// Valkey is down. The metrics block is included in both cases.
/// @route GET /api/health
/// @tag Health
/// @scope http
/// @security none
/// @return 200: $HealthResponse "Process is up and Valkey answers PING"
/// @return 503: $HealthResponse "Valkey is down; body still carries the metrics"
pub async fn health(State(state): State<HealthState>) -> (StatusCode, Json<HealthResponse>) {
    let up = state.valkey_up().await;
    let body = HealthResponse {
        ok: up,
        valkey: if up {
            "up".to_owned()
        } else {
            "down".to_owned()
        },
        draining: state.draining(),
        ytdlp: HealthYtDlp {
            metrics: metrics_body(state.metrics()),
            statistics: state.statistics().await,
        },
        rate_limit: state.rate_limit(),
    };
    let status = if up {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    (status, Json(body))
}

/// Readiness probe.
/// `200` when ready to serve traffic, `503` while draining or when Valkey
/// is down.
/// @route GET /api/ready
/// @tag Health
/// @scope http
/// @security none
/// @return 200: $ReadyResponse "Ready to serve traffic"
/// @return 503: $ReadyResponse "Draining or Valkey is down"
pub async fn ready(State(state): State<HealthState>) -> (StatusCode, Json<ReadyResponse>) {
    let draining = state.draining();
    let up = state.valkey_up().await;
    let ready = !draining && up;
    let body = ReadyResponse {
        ok: ready,
        ready,
        draining,
        valkey: if up {
            "up".to_owned()
        } else {
            "down".to_owned()
        },
    };
    let status = if ready {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    (status, Json(body))
}

/// Router serving `GET /api/health` and `GET /api/ready`. Merge with the
/// other routers.
pub fn router(state: HealthState) -> Router {
    Router::new()
        .route("/api/health", get(health))
        .route("/api/ready", get(ready))
        .with_state(state)
}
