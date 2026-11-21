//! Production wiring for `GET`/`HEAD /api/media/proxy/{token}` (T20).
//!
//! Builds the concrete [`ProxyState`](crate::media::proxy::ProxyState) over
//! the Valkey [`Store`](crate::storage::valkey::Store): token backend, room check,
//! no-op stale hook, HLS rewrite, system DNS, and a
//! manual-redirect transport. Rate layers (IP 240/min, token 120/min) are
//! installed by [`crate::media::proxy::router`].

use axum::Router;

use crate::api::ws::Fanout;
use crate::config::ServeConfig;
use crate::media::proxy::{ProxyHls, ProxyState, ReqwestUpstream, SystemDns};
use crate::media::url_safety::AllowList;
use crate::realtime::playlist_stale_refresh::StaleRefresh;
use crate::storage::valkey::Store;

/// Build the proxy route for a connected store. Fails startup on a
/// malformed `PROXY_ALLOW_PRIVATE_HOSTS` entry (fail closed, loud). The
/// stale-refresh hook re-resolves expired items through the T19 resolver and
/// fans out `room:snapshot` on `fanout`.
pub fn router(store: Store, config: &ServeConfig, fanout: Fanout) -> Result<Router, String> {
    router_with_metrics(
        store,
        config,
        fanout,
        crate::ratelimit::RateLimitMetrics::new(),
    )
}

/// Build the proxy route counting 429s into `metrics` (the handle
/// `/api/health` snapshots). Same failure behavior as [`router`].
pub fn router_with_metrics(
    store: Store,
    config: &ServeConfig,
    fanout: Fanout,
    metrics: crate::ratelimit::RateLimitMetrics,
) -> Result<Router, String> {
    let allow = AllowList::from_entries(&config.proxy_allow_private_hosts)
        .map_err(|e| format!("invalid PROXY_ALLOW_PRIVATE_HOSTS: {e}"))?;
    Ok(crate::media::proxy::router_with_metrics(
        ProxyState {
            tokens: store.clone(),
            dns: SystemDns,
            upstream: ReqwestUpstream::new()
                .map_err(|e| format!("media egress client failed: {e}"))?,
            rooms: store.clone(),
            stale_hook: StaleRefresh::live(&store, &fanout, config),
            hls: ProxyHls::new(store, SystemDns, allow.clone()),
            allow,
        },
        metrics,
    ))
}
