//! Production wiring for `GET`/`HEAD /api/media/proxy/{token}` (T20).
//!
//! Builds the concrete [`ProxyState`](crate::media::proxy::ProxyState) over
//! the Valkey [`Store`](crate::store::Store): token backend, room check,
//! no-op stale hook, HLS rewrite, system DNS, and a
//! manual-redirect transport. Rate layers (IP 240/min, token 120/min) are
//! installed by [`crate::media::proxy::router`].

use axum::Router;

use crate::config::ServeConfig;
use crate::media::proxy::{NoopStaleRefresh, ProxyHls, ProxyState, ReqwestUpstream, SystemDns};
use crate::media::url_safety::AllowList;
use crate::store::Store;

/// Build the proxy route for a connected store. Fails startup on a
/// malformed `PROXY_ALLOW_PRIVATE_HOSTS` entry (fail closed, loud).
pub fn router(store: Store, config: &ServeConfig) -> Result<Router, String> {
    router_with_metrics(store, config, crate::ratelimit::RateLimitMetrics::new())
}

/// Build the proxy route counting 429s into `metrics` (the handle
/// `/api/health` snapshots). Same failure behavior as [`router`].
pub fn router_with_metrics(
    store: Store,
    config: &ServeConfig,
    metrics: crate::ratelimit::RateLimitMetrics,
) -> Result<Router, String> {
    let allow = AllowList::from_entries(&config.proxy_allow_private_hosts)
        .map_err(|e| format!("invalid PROXY_ALLOW_PRIVATE_HOSTS: {e}"))?;
    Ok(crate::media::proxy::router_with_metrics(
        ProxyState {
            tokens: store.clone(),
            dns: SystemDns,
            upstream: ReqwestUpstream::new(),
            rooms: store.clone(),
            stale_hook: NoopStaleRefresh,
            hls: ProxyHls::new(store, SystemDns, allow.clone()),
            allow,
        },
        metrics,
    ))
}
