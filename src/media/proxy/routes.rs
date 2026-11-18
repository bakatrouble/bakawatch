//! `GET`/`HEAD /api/media/proxy/{token}` route with its PLAN §2.7 layers.
//!
//! Split out of [`super::handler`] to keep that file under the 400-line
//! cap. Each counter middleware ([`crate::ratelimit::count_rejections`])
//! sits outer to its own governor, so the innermost rejection wins and an
//! outer counter skips the marked response (see
//! [`crate::ratelimit::metrics`]).

use crate::media::proxy::handler::{ProxyState, RoomExists, proxy_handler};
use crate::media::proxy::hooks::{HlsRewrite, StaleRefreshHook};
use crate::media::proxy::store::TokenStore;
use crate::media::proxy::transport::UpstreamTransport;
use crate::media::url_safety::dns::DnsLookup;
use crate::ratelimit::{PROXY_IP, PROXY_TOKEN, RejectionCounter, count_rejections};

/// Route with the PLAN §2.7 layers: per-IP 240/min (outer) + per-token
/// 120/min (inner). Counts 429s into a fresh counter; use
/// [`router_with_metrics`] to share one.
pub fn router<S, D, T, R, K, H>(state: ProxyState<S, D, T, R, K, H>) -> axum::Router
where
    S: TokenStore + Clone + Send + Sync + 'static,
    D: DnsLookup + Clone + Send + Sync + 'static,
    T: UpstreamTransport + Clone + Send + Sync + 'static,
    R: RoomExists + Clone + Send + Sync + 'static,
    K: StaleRefreshHook + Clone + Send + Sync + 'static,
    H: HlsRewrite + Clone + Send + Sync + 'static,
{
    router_with_metrics(state, crate::ratelimit::RateLimitMetrics::new())
}

/// Same route counting 429s into `metrics` (snapshotted by `/api/health`).
pub fn router_with_metrics<S, D, T, R, K, H>(
    state: ProxyState<S, D, T, R, K, H>,
    metrics: crate::ratelimit::RateLimitMetrics,
) -> axum::Router
where
    S: TokenStore + Clone + Send + Sync + 'static,
    D: DnsLookup + Clone + Send + Sync + 'static,
    T: UpstreamTransport + Clone + Send + Sync + 'static,
    R: RoomExists + Clone + Send + Sync + 'static,
    K: StaleRefreshHook + Clone + Send + Sync + 'static,
    H: HlsRewrite + Clone + Send + Sync + 'static,
{
    axum::Router::new()
        .route(
            "/api/media/proxy/{token}",
            axum::routing::get(proxy_handler::<S, D, T, R, K, H>)
                .head(proxy_handler::<S, D, T, R, K, H>),
        )
        .layer(crate::ratelimit::http::proxy_token_limit())
        .layer(axum::middleware::from_fn_with_state(
            RejectionCounter::new(metrics.clone(), PROXY_TOKEN),
            count_rejections,
        ))
        .layer(crate::ratelimit::http::proxy_ip_limit())
        .layer(axum::middleware::from_fn_with_state(
            RejectionCounter::new(metrics, PROXY_IP),
            count_rejections,
        ))
        .with_state(state)
}
