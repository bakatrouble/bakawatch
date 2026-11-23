//! `GET`/`HEAD /api/media/proxy/{token}` route with its rate-limit layers.
//!
//! Split out of [`super::handler`] to keep that file under the 400-line
//! cap. The rate-limit layers live in the API crate (`ratelimit_layers`
//! module, over `bakawatch-ratelimit`), so
//! the route takes them as an injected closure: the production call site
//! passes the per-IP 240/min + per-token 120/min governors with their 429
//! counters (each counter middleware sits outer to its own governor, so the
//! innermost rejection wins and an outer counter skips the marked response).
//! Tests pass the identity closure. Error rendering is a second seam: the
//! handler reports [`ProxyError`](super::handler::ProxyError) and the
//! API crate maps it to its problem response, so this crate never imports
//! the API layer.

use axum::extract::Path;
use axum::http::{HeaderMap, Method};

use super::handler::{ProxyError, ProxyState, proxy_handler};
use super::hooks::{HlsRewrite, StaleRefreshHook};
use super::transport::UpstreamTransport;
use crate::url_safety::guard::DnsLookup;
use bakawatch_store::media::seams::RoomExists;
use bakawatch_store::tokens::TokenStore;

/// Route with the API crate's rate-limit layers applied by `apply_rate_limits`
/// and failures rendered by `map_error`. Tests use this with the identity
/// closure plus the API error mapping.
pub fn router<S, D, T, R, K, H>(
    state: ProxyState<S, D, T, R, K, H>,
    map_error: fn(ProxyError) -> axum::response::Response,
) -> axum::Router
where
    S: TokenStore + Clone + Send + Sync + 'static,
    D: DnsLookup + Clone + Send + Sync + 'static,
    T: UpstreamTransport + Clone + Send + Sync + 'static,
    R: RoomExists + Clone + Send + Sync + 'static,
    K: StaleRefreshHook + Clone + Send + Sync + 'static,
    H: HlsRewrite + Clone + Send + Sync + 'static,
{
    router_with(state, |router| router, map_error)
}

/// Same route with `apply_rate_limits` installed outer to the proxy handler
/// (the API crate passes its governors + 429 counters; tests pass `|r| r`).
pub fn router_with<S, D, T, R, K, H, F>(
    state: ProxyState<S, D, T, R, K, H>,
    apply_rate_limits: F,
    map_error: fn(ProxyError) -> axum::response::Response,
) -> axum::Router
where
    S: TokenStore + Clone + Send + Sync + 'static,
    D: DnsLookup + Clone + Send + Sync + 'static,
    T: UpstreamTransport + Clone + Send + Sync + 'static,
    R: RoomExists + Clone + Send + Sync + 'static,
    K: StaleRefreshHook + Clone + Send + Sync + 'static,
    H: HlsRewrite + Clone + Send + Sync + 'static,
    F: FnOnce(axum::Router) -> axum::Router,
{
    let handler = move |Path(token): Path<String>, method: Method, headers: HeaderMap| {
        let state = state.clone();
        async move {
            let range = headers
                .get("range")
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned);
            proxy_handler(&state, &token, method == Method::HEAD, range, map_error).await
        }
    };
    apply_rate_limits(axum::Router::new().route(
        "/media/proxy/{token}",
        axum::routing::get(handler.clone()).head(handler),
    ))
}
