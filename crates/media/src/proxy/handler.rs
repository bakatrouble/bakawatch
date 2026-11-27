//! `GET`/`HEAD /api/media/proxy/{token}` handler.
//!
//! Flow per request: load token → reject deleted rooms → SSRF re-check the
//! upstream URL → slide both TTLs → serve a synthetic playlist directly, or
//! fetch upstream with manual redirects (max 1 hop, each hop re-checked).
//! Upstream 401/403/404/410 means the stored CDN URL died: answer 409 and fire the
//! [`StaleRefreshHook`] (no-op default; HLS rewrite/room deletion run the real refresh).
//! HLS playlists go through the [`HlsRewrite`] hook ([`ProxyHls`](super::hls::ProxyHls)
//! rewrites child URLs to proxy tokens); bodies the hook passes through are
//! returned unchanged.
//!
//! Rate limits live on the route ([`super::routes::router_with`], wired by
//! the API crate: IP 2400/min, token 1200/min).

use axum::body::Body;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;

use super::headers::{hls_target_hint, passthrough_headers, playlist_headers};
use super::hooks::{HlsRewrite, HlsRewriteOutcome, StaleRefreshHook};
use super::transport::{FetchFailure, FetchedMedia, UpstreamTransport, fetch_media, header_value};
use bakawatch_egress::guard::AllowList;
use bakawatch_egress::guard::DnsLookup;
use bakawatch_store::Store;
use bakawatch_store::repos::tokens::ProxyPayload;
use bakawatch_store::repos::tokens::url_sha256_hex;
use bakawatch_store::valkey::MEDIA_PROXY_TTL_SECS;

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
#[must_use]
pub fn is_stale_upstream_status(status: u16) -> bool {
    matches!(status, 401 | 403 | 404 | 410)
}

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
    /// Stale-upstream signal (HLS rewrite/room deletion run the real refresh).
    pub stale_hook: K,
    /// HLS rewrite ([`ProxyHls`](super::hls::ProxyHls)).
    pub hls: H,
    /// `PROXY_ALLOW_PRIVATE_HOSTS` exemption list.
    pub allow: AllowList,
}

/// The synthetic playlist (paired-HLS master), served directly and never
/// fetched. Fails closed: a body that still carries a raw upstream URI is
/// never served (guard against mint-layer regressions).
fn serve_synthetic_playlist(body: &str, head_only: bool) -> Result<Response, ProxyError> {
    if bakawatch_store::repos::tokens::synthetic_body_has_raw_uri(body) {
        tracing::warn!("media proxy refused synthetic body with raw URI");
        return error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "proxy_body_invalid",
            head_only,
        );
    }
    let headers = playlist_headers(PLAYLIST_CONTENT_TYPE);
    Ok(body_response(
        StatusCode::OK,
        headers,
        (!head_only).then(|| body.as_bytes().to_vec()),
    ))
}

/// Log an upstream non-success status.
fn log_upstream_status(status: u16) {
    tracing::warn!(
        upstream_status = status,
        "media proxy upstream answered a non-success status"
    );
}

/// Log a served response.
fn log_served(status: u16, bytes: usize) {
    tracing::debug!(status = status, bytes = bytes, "media proxy serve");
}

/// The proxy failure the API crate renders.
fn fail(status: StatusCode, message: &'static str, head_only: bool) -> ProxyError {
    ProxyError {
        status,
        message,
        head_only,
    }
}

/// Proxy failure for the API crate to render: bare status for `HEAD`, RFC
/// 9457 problem body for `GET`. The message is the existing `error` value,
/// unchanged.
fn error(
    status: StatusCode,
    message: &'static str,
    head_only: bool,
) -> Result<Response, ProxyError> {
    Err(fail(status, message, head_only))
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
/// @tag Media
/// @scope http
/// @security none
/// @operation-id proxy_handler_get_api_media_proxy_token
/// @path-param token: String "Proxy token minted at join time"
/// @return 200: { type: string, format: binary } application/octet-stream "Upstream bytes (full body or HLS playlist)"
/// @return 206: { type: string, format: binary } application/octet-stream "Upstream byte range"
/// @return 403: $ProblemBody application/problem+json "Upstream URL or redirect blocked by the SSRF guard"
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
    match state.serve_proxy(token, head_only, range).await {
        Ok(response) => response,
        Err(err) => map_error(err),
    }
}

/// Fetch media headers through a one-time proxy token.
/// The `HEAD` form of [`proxy_handler`]: status and headers only. Every
/// answer is bodiless, including failures (the handler records `head_only`
/// and the API crate renders a bare status), and the expired-upstream `409`
/// refresh check runs on `GET` only.
/// @route HEAD /api/media/proxy/{token}
/// @tag Media
/// @scope http
/// @security none
/// @operation-id proxy_handler_head_api_media_proxy_token
/// @path-param token: String "Proxy token minted at join time"
/// @return 200: "Upstream headers (no body)"
/// @return 206: "Upstream range headers (no body)"
/// @return 403: "Upstream URL or redirect blocked by the SSRF guard"
/// @return 404: "Unknown or expired token, or deleted room"
/// @return 429: "Over the IP or per-token rate limit"
/// @return 500: "Store or upstream failure"
/// @return 502: "Upstream fetch failed"
#[allow(dead_code, reason = "anchors the OpenAPI HEAD operation; never called")]
fn proxy_head_annotations() {}

impl<D, T, K, H> ProxyState<D, T, K, H> {
    /// Load the token payload, refusing expired tokens and deleted rooms.
    async fn load_payload(&self, token: &str, head_only: bool) -> Result<ProxyPayload, ProxyError> {
        let payload = match self.store.tokens.token_get(token).await {
            Ok(Some(payload)) => payload,
            Ok(None) => {
                return Err(fail(
                    StatusCode::NOT_FOUND,
                    "Proxy token expired",
                    head_only,
                ));
            }
            Err(_) => {
                return Err(fail(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "store_unavailable",
                    head_only,
                ));
            }
        };
        let Some(room_id) = payload.room_id.as_deref() else {
            return Ok(payload);
        };
        match self.store.live.room_exists(room_id).await {
            Ok(true) => Ok(payload),
            Ok(false) => Err(fail(
                StatusCode::NOT_FOUND,
                "Proxy token expired",
                head_only,
            )),
            Err(_) => Err(fail(
                StatusCode::INTERNAL_SERVER_ERROR,
                "store_unavailable",
                head_only,
            )),
        }
    }
}

impl<D, T, K, H> ProxyState<D, T, K, H>
where
    D: DnsLookup,
{
    /// SSRF re-check of the token's stored upstream URL.
    fn assert_upstream_allowed(&self, url: &str, head_only: bool) -> Result<(), ProxyError> {
        if let Err(ssrf) = bakawatch_egress::guard::assert_public_http_url_resolved_with_allowlist(
            url,
            &self.dns,
            &self.allow,
        ) {
            tracing::warn!(reason = %ssrf, "media proxy blocked upstream");
            return Err(fail(StatusCode::FORBIDDEN, "Forbidden upstream", head_only));
        }
        Ok(())
    }
}

impl<D, T, K, H> ProxyState<D, T, K, H> {
    /// Slide both token TTLs: both keys live 7 d from every hit.
    async fn slide_ttls(&self, token: &str, url: &str, head_only: bool) -> Result<(), ProxyError> {
        let url_hash = url_sha256_hex(url);
        if self
            .store
            .tokens
            .token_refresh(token, MEDIA_PROXY_TTL_SECS)
            .await
            .is_err()
            || self
                .store
                .tokens
                .by_url_refresh(&url_hash, MEDIA_PROXY_TTL_SECS)
                .await
                .is_err()
        {
            return Err(fail(
                StatusCode::INTERNAL_SERVER_ERROR,
                "store_unavailable",
                head_only,
            ));
        }
        Ok(())
    }
}

impl<D, T, K, H> ProxyState<D, T, K, H>
where
    H: HlsRewrite,
{
    /// The rewritten playlist response, when this request is an HLS playlist the
    /// hook rewrites.
    async fn rewritten_playlist(
        &self,
        payload: &ProxyPayload,
        fetched: &FetchedMedia,
        head_only: bool,
        range: Option<&str>,
    ) -> Option<Response> {
        if head_only || fetched.response.status != 200 || range.is_some() {
            return None;
        }
        let content_type =
            header_value(&fetched.response.headers, "content-type").unwrap_or_default();
        if !hls_target_hint(&fetched.target, content_type) {
            return None;
        }
        let HlsRewriteOutcome::Rewritten {
            body,
            content_type: rewritten_ct,
        } = self
            .hls
            .rewrite_playlist(
                fetched.response.body.clone(),
                content_type.to_owned(),
                fetched.target.clone(),
                payload.clone(),
            )
            .await
        else {
            return None;
        };
        let headers = playlist_headers(&rewritten_ct);
        Some(body_response(StatusCode::OK, headers, Some(body)))
    }
}

impl<D, T, K, H> ProxyState<D, T, K, H>
where
    D: DnsLookup,
    T: UpstreamTransport,
    K: StaleRefreshHook,
    H: HlsRewrite,
{
    /// Serve one proxy request. `head_only` selects `HEAD` semantics (status +
    /// headers, no body, and no JSON error bodies). Failures return
    /// [`ProxyError`] for the API crate to render.
    pub async fn serve_proxy(
        &self,
        token: &str,
        head_only: bool,
        range: Option<String>,
    ) -> Result<Response, ProxyError> {
        let payload = self.load_payload(token, head_only).await?;
        self.assert_upstream_allowed(&payload.url, head_only)?;
        self.slide_ttls(token, &payload.url, head_only).await?;

        if let Some(body) = payload.playlist_body.as_deref() {
            return serve_synthetic_playlist(body, head_only);
        }

        let fetched = match fetch_media(
            &self.upstream,
            &self.dns,
            &self.allow,
            &payload,
            head_only,
            range.as_deref(),
        )
        .await
        {
            Ok(fetched) => fetched,
            Err(FetchFailure::BlockedRedirect) => {
                return error(StatusCode::FORBIDDEN, "Forbidden redirect", head_only);
            }
            Err(FetchFailure::Upstream) => {
                return error(
                    StatusCode::BAD_GATEWAY,
                    "Failed to fetch upstream media",
                    head_only,
                );
            }
        };

        if !head_only && is_stale_upstream_status(fetched.response.status) {
            self.stale_hook.on_stale_upstream(&payload).await;
            return error(StatusCode::CONFLICT, "upstream_expired", head_only);
        }

        if !(200..300).contains(&fetched.response.status) {
            log_upstream_status(fetched.response.status);
            return error(
                StatusCode::BAD_GATEWAY,
                "Failed to fetch upstream media",
                head_only,
            );
        }

        // HLS rewrite seam: passthrough today, body returned unchanged.
        if let Some(response) = self
            .rewritten_playlist(&payload, &fetched, head_only, range.as_deref())
            .await
        {
            return Ok(response);
        }

        log_served(fetched.response.status, fetched.response.body.len());
        let status =
            StatusCode::from_u16(fetched.response.status).unwrap_or(StatusCode::BAD_GATEWAY);
        let headers = passthrough_headers(&fetched.response.headers, range.as_deref());
        Ok(body_response(
            status,
            headers,
            (!head_only).then_some(fetched.response.body),
        ))
    }
}
