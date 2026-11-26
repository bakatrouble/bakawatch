//! Production wiring for `GET`/`HEAD /api/media/proxy/{token}` (T20).
//!
//! Builds the concrete [`ProxyState`](crate::media::proxy::ProxyState) over
//! the Valkey [`Store`](crate::storage::valkey::Store): token backend, room check,
//! no-op stale hook, HLS rewrite, system DNS, and a
//! manual-redirect transport. Rate layers (IP 2400/min, token 1200/min) are
//! installed by the injected closure passed to
//! [`router_with`](bakawatch_media::proxy::router_with); failures render
//! through [`proxy_error_response`].

use axum::Router;
use axum::response::Response;

use crate::ratelimit_layers::{proxy_ip_limit, proxy_token_limit};
use crate::routes::http_problem::problem_response;
use bakawatch_egress::dns::SystemDns;
use bakawatch_egress::guard::AllowList;
use bakawatch_media::config::MediaArgs;
use bakawatch_media::proxy::{ProxyError, ProxyHls, ProxyState, ReqwestUpstream};
use bakawatch_ratelimit::keys::ClientIpExtractor;
use bakawatch_ratelimit::metrics::{PROXY_IP, PROXY_TOKEN, RejectionCounter, count_rejections};
use bakawatch_realtime::config::WsConfig;
use bakawatch_realtime::hub::fanout::Fanout;
use bakawatch_realtime::resolve::stale_refresh::StaleRefresh;
use bakawatch_store::Store;

/// Map a media proxy failure to its HTTP error: bare status for `HEAD`,
/// RFC 9457 problem response for `GET`. This is the media crate's error
/// rendering seam (the crate reports [`ProxyError`] and never imports the
/// API layer); integration tests reuse it so they assert the real shape.
#[must_use]
pub fn proxy_error_response(err: ProxyError) -> Response {
    if err.head_only {
        let mut response = Response::new(axum::body::Body::empty());
        *response.status_mut() = err.status;
        return response;
    }
    problem_response(err.status, err.message, None)
}

/// Build the proxy route for a connected store. Fails startup on a
/// malformed `PROXY_ALLOW_PRIVATE_HOSTS` entry (fail closed, loud). The
/// stale-refresh hook re-resolves expired items through the T19 resolver and
/// fans out `room:snapshot` on `fanout`.
pub fn router(
    store: &Store,
    media: &MediaArgs,
    ws_config: &WsConfig,
    fanout: &Fanout,
) -> Result<Router, String> {
    router_with_metrics(
        store,
        media,
        ws_config,
        fanout,
        bakawatch_ratelimit::metrics::RateLimitMetrics::new(),
        ClientIpExtractor::new(),
    )
}

/// Build the proxy route counting 429s into `metrics` (the handle
/// `/api/health` snapshots), keying the per-IP limit on `client_ip`. Same
/// failure behavior as [`router`].
pub fn router_with_metrics(
    store: &Store,
    media: &MediaArgs,
    ws_config: &WsConfig,
    fanout: &Fanout,
    metrics: bakawatch_ratelimit::metrics::RateLimitMetrics,
    client_ip: ClientIpExtractor,
) -> Result<Router, String> {
    let allow = AllowList::from_entries(&media.proxy_allow_private_hosts_normalized())
        .map_err(|e| format!("invalid PROXY_ALLOW_PRIVATE_HOSTS: {e}"))?;
    Ok(bakawatch_media::proxy::router_with(
        ProxyState {
            store: store.clone(),
            dns: SystemDns,
            upstream: ReqwestUpstream::new()
                .map_err(|e| format!("media egress client failed: {e}"))?,
            stale_hook: StaleRefresh::live(store, fanout, ws_config),
            hls: ProxyHls::new(store.clone(), SystemDns, allow.clone()),
            allow,
        },
        |router| {
            router
                .layer(proxy_token_limit())
                .layer(axum::middleware::from_fn_with_state(
                    RejectionCounter::new(metrics.clone(), PROXY_TOKEN),
                    count_rejections,
                ))
                .layer(proxy_ip_limit(client_ip))
                .layer(axum::middleware::from_fn_with_state(
                    RejectionCounter::new(metrics, PROXY_IP),
                    count_rejections,
                ))
        },
        proxy_error_response,
    ))
}
