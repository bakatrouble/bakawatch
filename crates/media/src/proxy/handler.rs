//! `GET`/`HEAD /api/media/proxy/{token}` handler (T20).
//!
//! Flow per request: load token → reject deleted rooms → SSRF re-check the
//! upstream URL → slide both TTLs → serve a synthetic playlist directly, or
//! fetch upstream with manual redirects (max 1 hop, each hop re-checked).
//! Upstream 401/403/404/410 means the stored CDN URL died: answer 409 and fire the
//! [`StaleRefreshHook`] (no-op default; T21/T25 run the real refresh).
//! HLS playlists go through the [`HlsRewrite`] hook ([`ProxyHls`](super::hls::ProxyHls)
//! rewrites child URLs to proxy tokens); bodies the hook passes through are
//! returned unchanged.
//!
//! Rate limits live on the route ([`super::routes::router_with`], wired by
//! the API crate: IP 240/min, token 120/min).

use axum::body::Body;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use url::Url;

use super::headers::{DEFAULT_FETCH_UA, hls_target_hint, passthrough_headers, playlist_headers};
use super::hooks::{HlsRewrite, HlsRewriteOutcome, StaleRefreshHook};
use super::transport::{UpstreamRequest, UpstreamTransport};
use bakawatch_egress::guard::AllowList;
use bakawatch_egress::guard::DnsLookup;
use bakawatch_store::Store;
use bakawatch_store::tokens::url_sha256_hex;
use bakawatch_store::valkey::conn::MEDIA_PROXY_TTL_SECS;

/// Proxy failure the API crate maps to an HTTP error: a bare status for
/// `HEAD`, an RFC 9457 problem response for `GET`. Carrying the rendering
/// decision out keeps the API-layer `problem_response` out of this crate;
/// the API mapping lives next to the production route.
#[derive(Clone, Copy, Debug)]
pub struct ProxyError {
    /// HTTP status to answer.
    pub status: StatusCode,
    /// Stable error code (the existing `error` value, unchanged).
    pub message: &'static str,
    /// `true` for `HEAD` (bare status, no body).
    pub head_only: bool,
}
/// Upstream statuses that usually mean signed CDN URLs died: 401/403 for
/// rejected signatures, 404/410 for media that the CDN no longer serves
/// under the stored URL (seen on a day-old YouTube item answering 404).
fn is_stale_upstream_status(status: u16) -> bool {
    matches!(status, 401 | 403 | 404 | 410)
}

/// Maximum redirect hops per proxy request (1 hop).
const MAX_REDIRECT_HOPS: u8 = 1;

/// Content type for directly served playlists.
const PLAYLIST_CONTENT_TYPE: &str = "application/vnd.apple.mpegurl; charset=utf-8";

/// Shared proxy state. Generic over the DNS, upstream, stale-hook, and HLS
/// seams so tests inject fakes (fake DNS, scripted upstream) with zero
/// network. Tokens and room existence come from the store handle.
#[derive(Clone, Debug)]
pub struct ProxyState<D, T, K, H> {
    /// The store: proxy tokens (7 d sliding TTL) and room existence
    /// (deleted rooms reject their tokens).
    pub store: Store,
    /// DNS for the SSRF re-resolve check.
    pub dns: D,
    /// Manual-redirect upstream transport.
    pub upstream: T,
    /// Stale-upstream signal (T21/T25 run the real refresh).
    pub stale_hook: K,
    /// HLS rewrite (T21 [`ProxyHls`](super::hls::ProxyHls)).
    pub hls: H,
    /// `PROXY_ALLOW_PRIVATE_HOSTS` exemption list.
    pub allow: AllowList,
}

/// Serve one proxy request. `head_only` selects `HEAD` semantics (status +
/// headers, no body, and no JSON error bodies). Failures return
/// [`ProxyError`] for the API crate to render.
#[allow(
    clippy::too_many_lines,
    reason = "one request pipeline; each step depends on the previous one"
)]
pub async fn serve_proxy<D, T, K, H>(
    state: &ProxyState<D, T, K, H>,
    token: &str,
    head_only: bool,
    range: Option<String>,
) -> Result<Response, ProxyError>
where
    D: DnsLookup,
    T: UpstreamTransport,
    K: StaleRefreshHook,
    H: HlsRewrite,
{
    let payload = match state.store.tokens.token_get(token).await {
        Ok(Some(payload)) => payload,
        Ok(None) => return error(StatusCode::NOT_FOUND, "Proxy token expired", head_only),
        Err(_) => {
            return error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "store_unavailable",
                head_only,
            );
        }
    };

    if let Some(room_id) = payload.room_id.as_deref() {
        match state.store.live.room_exists(room_id).await {
            Ok(true) => {}
            Ok(false) => return error(StatusCode::NOT_FOUND, "Proxy token expired", head_only),
            Err(_) => {
                return error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "store_unavailable",
                    head_only,
                );
            }
        }
    }

    if let Err(ssrf) = bakawatch_egress::guard::assert_public_http_url_resolved_with_allowlist(
        &payload.url,
        &state.dns,
        &state.allow,
    ) {
        tracing::warn!(reason = %ssrf, "media proxy blocked upstream");
        return error(StatusCode::FORBIDDEN, "Forbidden upstream", head_only);
    }

    // Sliding expiry: both keys live 7 d from every hit.
    let url_hash = url_sha256_hex(&payload.url);
    if state
        .store
        .tokens
        .token_refresh(token, MEDIA_PROXY_TTL_SECS)
        .await
        .is_err()
        || state
            .store
            .tokens
            .by_url_refresh(&url_hash, MEDIA_PROXY_TTL_SECS)
            .await
            .is_err()
    {
        return error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "store_unavailable",
            head_only,
        );
    }

    // Synthetic playlist (paired-HLS master): served directly, never fetched.
    // Fail closed: a body that still carries a raw upstream URI is never
    // served (S09 guard against mint-layer regressions).
    if let Some(body) = payload.playlist_body.as_deref() {
        if bakawatch_store::tokens::synthetic_body_has_raw_uri(body) {
            tracing::warn!("media proxy refused synthetic body with raw URI");
            return error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "proxy_body_invalid",
                head_only,
            );
        }
        let headers = playlist_headers(PLAYLIST_CONTENT_TYPE);
        return Ok(body_response(
            StatusCode::OK,
            headers,
            (!head_only).then(|| body.as_bytes().to_vec()),
        ));
    }

    let upstream_request = UpstreamRequest {
        url: payload.url.clone(),
        head: head_only,
        user_agent: payload
            .user_agent
            .clone()
            .unwrap_or_else(|| DEFAULT_FETCH_UA.to_owned()),
        referer: payload.referer.clone(),
        range: range.clone(),
    };
    let mut target = payload.url.clone();
    let mut response = match state.upstream.fetch(upstream_request).await {
        Ok(response) => response,
        Err(e) => {
            tracing::warn!(error = %e, "media proxy upstream fetch failed");
            return error(
                StatusCode::BAD_GATEWAY,
                "Failed to fetch upstream media",
                head_only,
            );
        }
    };

    // Manual redirect: one hop max, re-checked through the SSRF gate.
    for _ in 0..MAX_REDIRECT_HOPS {
        if !(300..400).contains(&response.status) {
            break;
        }
        let Some(location) = response
            .headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("location"))
            .map(|(_, value)| value.clone())
        else {
            break;
        };
        let redirected = match Url::parse(&target).and_then(|base| base.join(&location)) {
            Ok(url) => url.to_string(),
            Err(_) => {
                return error(
                    StatusCode::BAD_GATEWAY,
                    "Failed to fetch upstream media",
                    head_only,
                );
            }
        };
        if let Err(ssrf) = bakawatch_egress::guard::assert_public_http_url_resolved_with_allowlist(
            &redirected,
            &state.dns,
            &state.allow,
        ) {
            tracing::warn!(reason = %ssrf, "media proxy blocked redirect");
            return error(StatusCode::FORBIDDEN, "Forbidden redirect", head_only);
        }
        target = redirected;
        let follow = UpstreamRequest {
            url: target.clone(),
            head: head_only,
            user_agent: payload
                .user_agent
                .clone()
                .unwrap_or_else(|| DEFAULT_FETCH_UA.to_owned()),
            referer: payload.referer.clone(),
            range: range.clone(),
        };
        response = match state.upstream.fetch(follow).await {
            Ok(response) => response,
            Err(e) => {
                tracing::warn!(error = %e, "media proxy redirect fetch failed");
                return error(
                    StatusCode::BAD_GATEWAY,
                    "Failed to fetch upstream media",
                    head_only,
                );
            }
        };
    }

    if !head_only && is_stale_upstream_status(response.status) {
        state.stale_hook.on_stale_upstream(&payload).await;
        return error(StatusCode::CONFLICT, "upstream_expired", head_only);
    }

    if !(200..300).contains(&response.status) {
        tracing::warn!(
            upstream_status = response.status,
            "media proxy upstream answered a non-success status"
        );
        return error(
            StatusCode::BAD_GATEWAY,
            "Failed to fetch upstream media",
            head_only,
        );
    }

    let content_type = response
        .headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("content-type"))
        .map_or_default(|(_, value)| value.clone());

    // HLS rewrite seam (T21): passthrough today, body returned unchanged.
    if !head_only
        && response.status == 200
        && range.is_none()
        && hls_target_hint(&target, &content_type)
        && let HlsRewriteOutcome::Rewritten {
            body,
            content_type: rewritten_ct,
        } = state
            .hls
            .rewrite_playlist(
                response.body.clone(),
                content_type,
                target.clone(),
                payload.clone(),
            )
            .await
    {
        let headers = playlist_headers(&rewritten_ct);
        return Ok(body_response(StatusCode::OK, headers, Some(body)));
    }

    tracing::debug!(
        status = response.status,
        bytes = response.body.len(),
        "media proxy serve"
    );
    let status = StatusCode::from_u16(response.status).unwrap_or(StatusCode::BAD_GATEWAY);
    let headers = passthrough_headers(&response.headers, range.as_deref());
    Ok(body_response(
        status,
        headers,
        (!head_only).then_some(response.body),
    ))
}

/// Proxy failure for the API crate to render: bare status for `HEAD`, RFC
/// 9457 problem body for `GET`. The message is the existing `error` value,
/// unchanged.
fn error(
    status: StatusCode,
    message: &'static str,
    head_only: bool,
) -> Result<Response, ProxyError> {
    Err(ProxyError {
        status,
        message,
        head_only,
    })
}

fn body_response(status: StatusCode, headers: HeaderMap, body: Option<Vec<u8>>) -> Response {
    // `passthrough_headers`/`playlist_headers` only insert pre-validated
    // values, so field assignment cannot fail (unlike the builder).
    let mut response = Response::new(Body::from(body.unwrap_or_default()));
    *response.status_mut() = status;
    *response.headers_mut() = headers;
    response
}

/// Fetch media bytes through a one-time proxy token.
/// Mints nothing: the token was minted at join time. Serves upstream bytes
/// (full body or rewritten HLS playlist), honoring range requests.
/// Crate-visible so the route constructors can live in their own module.
/// @route GET /api/media/proxy/{token}
/// @route HEAD /api/media/proxy/{token}
/// @tag Media
/// @scope http
/// @security none
/// @path-param token: String "Proxy token minted at join time"
/// @return 200: { type: string, format: binary } application/octet-stream "Upstream bytes (full body or HLS playlist)"
/// @return 206: { type: string, format: binary } application/octet-stream "Upstream byte range"
/// @return 404: $ProblemBody application/problem+json "Unknown token or deleted room"
/// @return 409: $ProblemBody application/problem+json "Signed upstream URL expired; refresh runs async"
/// @return 429: $ProblemBody application/problem+json "Over the IP or per-token rate limit"
/// @return 500: $ProblemBody application/problem+json "Store or upstream failure"
/// @return 502: $ProblemBody application/problem+json "Upstream fetch failed"
pub(crate) async fn proxy_handler<D, T, K, H>(
    state: &ProxyState<D, T, K, H>,
    token: &str,
    head_only: bool,
    range: Option<String>,
    map_error: fn(ProxyError) -> Response,
) -> Response
where
    D: DnsLookup,
    T: UpstreamTransport,
    K: StaleRefreshHook,
    H: HlsRewrite,
{
    match serve_proxy(state, token, head_only, range).await {
        Ok(response) => response,
        Err(err) => map_error(err),
    }
}

#[cfg(test)]
mod stale_status_tests {
    use super::is_stale_upstream_status;

    #[test]
    fn dead_signed_url_statuses_are_stale() {
        for status in [401, 403, 404, 410] {
            assert!(is_stale_upstream_status(status), "{status}");
        }
    }

    #[test]
    fn other_upstream_statuses_are_not_stale() {
        for status in [200, 206, 416, 429, 500, 502] {
            assert!(!is_stale_upstream_status(status), "{status}");
        }
    }
}
