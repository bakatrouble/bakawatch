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
use serde_json::{Value, json};

use crate::media::ytdlp::{YtDlp, YtDlpMetrics};
use crate::ratelimit::RateLimitMetrics;
use crate::storage::valkey::Store;
use crate::ws::WsState;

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
    pub fn live(store: Option<Store>, ws: WsState, ytdlp: Option<YtDlp>) -> Self {
        let ping_store = store.clone();
        let ping_valkey = Arc::new(move || {
            let store = ping_store.clone();
            Box::pin(async move {
                match store {
                    Some(ref store) => store.is_healthy().await,
                    None => false,
                }
            }) as PingFuture
        });
        let drain_ws = ws.clone();
        let is_draining = Arc::new(move || drain_ws.is_draining());
        let metrics_ytdlp = ytdlp.clone();
        let ytdlp_metrics = Arc::new(move || {
            metrics_ytdlp
                .clone()
                .map(|handle| handle.metrics())
                .unwrap_or_default()
        });
        let stats_ytdlp = ytdlp.clone();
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
    pub fn with_rate_metrics(self, metrics: RateLimitMetrics) -> Self {
        Self {
            rate_limit: Arc::new(move || metrics.snapshot()),
            ..self
        }
    }

    /// Test state: canned Valkey/drain results, caller-supplied metrics and
    /// statistics JSON.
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
fn metrics_body(metrics: YtDlpMetrics) -> Value {
    json!({
        "videoFetched": metrics.video_fetched,
        "videoFetchFailed": metrics.video_fetch_failed,
        "formatsSelected": metrics.formats_selected,
        "postprocessStarted": metrics.postprocess_started,
        "postprocessCompleted": metrics.postprocess_completed,
        "postprocessFailed": metrics.postprocess_failed,
    })
}

/// Liveness handler: 200 when Valkey answers `PING`, else 503. The metrics
/// block is included in both cases.
#[utoipa::path(
    get,
    path = "/api/health",
    responses(
        (status = 200, description = "Process is up and Valkey answers PING", body = serde_json::Value),
        (status = 503, description = "Valkey is down; body still carries the metrics", body = serde_json::Value)
    )
)]
pub async fn health(State(state): State<HealthState>) -> (StatusCode, Json<Value>) {
    let up = state.valkey_up().await;
    let body = json!({
        "ok": up,
        "valkey": if up { "up" } else { "down" },
        "draining": state.draining(),
        "ytDlp": {
            "metrics": metrics_body(state.metrics()),
            "statistics": state.statistics().await,
        },
        "rateLimit": state.rate_limit(),
    });
    let status = if up {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    (status, Json(body))
}

/// Readiness handler: 503 while draining or when Valkey is down, else 200.
#[utoipa::path(
    get,
    path = "/api/ready",
    responses(
        (status = 200, description = "Ready to serve traffic", body = serde_json::Value),
        (status = 503, description = "Draining or Valkey is down", body = serde_json::Value)
    )
)]
pub async fn ready(State(state): State<HealthState>) -> (StatusCode, Json<Value>) {
    let draining = state.draining();
    let up = state.valkey_up().await;
    let ready = !draining && up;
    let body = json!({
        "ok": ready,
        "ready": ready,
        "draining": draining,
        "valkey": if up { "up" } else { "down" },
    });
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
