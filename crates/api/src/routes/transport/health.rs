//! Liveness and readiness probes: `GET /api/health`, `GET /api/ready`.
//!
//! * `/api/health`: liveness. 200 when the process is up and Valkey answers
//!   `PING`, 503 when Valkey is down (the body still carries the metrics).
//!   Shape: `{ok, valkey, draining, ytDlp: {metrics, statistics}, rateLimit: {limits}}`,
//!   camelCase keys except the `rateLimit.limits` names.
//!   `ytDlp.metrics` is our hook-counter snapshot ([`YtDlpMetrics`]);
//!   `ytDlp.statistics` is the crate `statistics` tracker's own snapshot
//!   JSON (its `GlobalSnapshot` serde shape), or `null` when no yt-dlp
//!   handle is attached.
//! * `/api/ready`: readiness. 503 while draining or when the Valkey `PING`
//!   fails, else 200. Shape: `{ok, ready, draining, valkey: "up" | "down"}`.
//!
//! Rate-limit metrics come from our own per-limit 429 counters (see
//! `bakawatch_ratelimit::metrics`): `tower-governor` exposes none. The
//! in-process WS buckets
//! (`bakawatch_ratelimit::room::RoomLimits`) have no shared
//! instance to read and stay unreported.
//!
//! [`HealthState`] is built from closures so tests can inject a fake Valkey
//! ping, fake yt-dlp metrics, and a canned rate-limit snapshot; production
//! uses [`HealthState::live`] with the real [`Store`], [`RoomHub`], the
//! shared [`YtDlp`] handle, and the shared
//! [`RateLimitMetrics`](bakawatch_ratelimit::metrics::RateLimitMetrics)
//! (attached via [`HealthState::with_rate_metrics`]).

use bakawatch_schema::http::HealthResponse;
use bakawatch_schema::http::HealthYtDlp;
use bakawatch_schema::http::RateLimitSnapshot;
use bakawatch_schema::http::ReadyResponse;
use bakawatch_schema::http::ValkeyStatus;
use bakawatch_schema::http::VersionResponse;
use bakawatch_schema::http::system::YtDlpMetrics;
use serde_json::Value;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use axum::{Json, Router, extract::State, http::StatusCode, routing::get};

use bakawatch_media::ytdlp::YtDlp;
use bakawatch_ratelimit::metrics::RateLimitMetrics;
use bakawatch_realtime::hub::RoomHub;
use bakawatch_store::Store;

/// Boxed Valkey ping future (owned data only, so handlers stay `'static`).
type PingFuture = Pin<Box<dyn Future<Output = bool> + Send + 'static>>;
/// Boxed yt-dlp statistics future (owned data only). `None` with no handle.
type StatisticsFuture = Pin<Box<dyn Future<Output = Option<Value>> + Send + 'static>>;

/// Shared health-probe state: Valkey ping, drain flag, yt-dlp metrics, and
/// the rate-limit rejection snapshot. Clone shares the underlying closures
/// and handles.
#[derive(Clone)]
pub struct HealthState {
    ping_valkey: Arc<dyn Fn() -> PingFuture + Send + Sync>,
    is_draining: Arc<dyn Fn() -> bool + Send + Sync>,
    ytdlp_metrics: Arc<dyn Fn() -> YtDlpMetrics + Send + Sync>,
    ytdlp_statistics: Arc<dyn Fn() -> StatisticsFuture + Send + Sync>,
    rate_limit: Arc<dyn Fn() -> RateLimitSnapshot + Send + Sync>,
}

impl HealthState {
    /// Production state: pings the real [`Store`] via [`Store::is_healthy`],
    /// reads the drain flag from [`RoomHub::is_draining`], and reports the
    /// [`YtDlp`] hook counters plus crate statistics snapshot. Either or both
    /// of `store` and `ytdlp` may be `None` while later tickets wire them in:
    /// a missing store reads as Valkey down, a missing handle as zeroed
    /// metrics and a `null` statistics snapshot.
    #[must_use]
    pub fn live(store: &Store, hub: &RoomHub, ytdlp: Option<&YtDlp>) -> Self {
        let ping_store = store.clone();
        let ping_valkey = Arc::new(move || {
            let store = ping_store.clone();
            Box::pin(async move { store.is_healthy().await }) as PingFuture
        });
        let drain_hub = hub.clone();
        let is_draining = Arc::new(move || drain_hub.is_draining());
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
                    Some(handle) => Some(handle.statistics_json().await),
                    None => None,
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

    /// Attach the shared rate-limit rejection counters: the same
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
    /// statistics (`None` for the no-handle shape).
    #[cfg(feature = "test-helpers")]
    #[must_use]
    pub fn fake(
        valkey_up: bool,
        draining: bool,
        metrics: YtDlpMetrics,
        statistics: Option<Value>,
    ) -> Self {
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

    async fn statistics(&self) -> Option<Value> {
        (self.ytdlp_statistics)().await
    }

    fn rate_limit(&self) -> RateLimitSnapshot {
        (self.rate_limit)()
    }
}

impl std::fmt::Debug for HealthState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HealthState").finish_non_exhaustive()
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
        valkey: ValkeyStatus::of(up),
        draining: state.draining(),
        ytdlp: HealthYtDlp {
            metrics: state.metrics(),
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
        valkey: ValkeyStatus::of(up),
    };
    let status = if ready {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    (status, Json(body))
}

/// Git revision of the running build: `BAKAWATCH_GIT_SHA` from the environment
/// (set by the container image), or `unknown` when it is unset or empty.
fn revision() -> String {
    std::env::var("BAKAWATCH_GIT_SHA")
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "unknown".to_owned())
}

/// Build revision.
/// @route GET /api/version
/// @tag Health
/// @scope http
/// @security none
/// @return 200: $VersionResponse "Git revision of the running build"
pub async fn version() -> Json<VersionResponse> {
    Json(VersionResponse {
        revision: revision(),
    })
}

/// Router serving `GET /api/health`, `GET /api/ready` and `GET /api/version`.
/// Merge with the other routers.
pub fn router(state: HealthState) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/ready", get(ready))
        .route("/version", get(version))
        .with_state(state)
}
