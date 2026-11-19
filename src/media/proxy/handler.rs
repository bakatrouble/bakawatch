//! `GET`/`HEAD /api/media/proxy/{token}` handler (T20, PLAN §2.2).
//!
//! Flow per request: load token → reject deleted rooms → SSRF re-check the
//! upstream URL → slide both TTLs → serve a synthetic playlist directly, or
//! fetch upstream with manual redirects (max 1 hop, each hop re-checked).
//! Upstream 401/403 means the signed CDN URL died: answer 409 and fire the
//! [`StaleRefreshHook`] (no-op default; T21/T25 run the real refresh).
//! HLS playlists go through the [`HlsRewrite`] hook ([`ProxyHls`](super::hls::ProxyHls)
//! rewrites child URLs to proxy tokens); bodies the hook passes through are
//! returned unchanged.
//!
//! Rate limits live on the route ([`super::routes::router`]: IP 240/min,
//! token 120/min).

use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::Response;
use thiserror::Error;
use url::Url;

use super::headers::{DEFAULT_FETCH_UA, hls_target_hint, passthrough_headers, playlist_headers};
use super::hooks::{HlsRewrite, HlsRewriteOutcome, StaleRefreshHook};
use super::store::TokenStore;
use super::token::url_sha256_hex;
use super::transport::{UpstreamRequest, UpstreamTransport};
use crate::media::url_safety::AllowList;
use crate::media::url_safety::dns::DnsLookup;
use crate::storage::valkey::Store;
use crate::storage::valkey::conn::MEDIA_PROXY_TTL_SECS;
/// Upstream statuses that usually mean signed CDN URLs died (old
/// `isStaleUpstreamStatus`).
fn is_stale_upstream_status(status: u16) -> bool {
    status == 401 || status == 403
}

/// Maximum redirect hops per proxy request (PLAN §2.2: 1 hop).
const MAX_REDIRECT_HOPS: u8 = 1;

/// Content type for directly served playlists (old `playlistResponse`).
const PLAYLIST_CONTENT_TYPE: &str = "application/vnd.apple.mpegurl; charset=utf-8";

/// Room-existence check for proxy tokens. The production impl reads the
/// room state key; T25 (room deletion) plugs in by replacing the impl.
/// Deleted rooms reject their tokens with 404 (PLAN §2.10).
pub trait RoomExists: Clone + Send + Sync {
    /// `true` when the room still exists.
    fn room_exists(
        &self,
        room_id: &str,
    ) -> impl Future<Output = Result<bool, RoomCheckError>> + Send;
}

/// Room-check failures (store unreachable: fail closed with 500).
#[derive(Debug, Error)]
pub enum RoomCheckError {
    /// The store could not answer.
    #[error("room check unavailable: {0}")]
    Store(String),
}

impl From<crate::storage::valkey::StoreError> for RoomCheckError {
    fn from(err: crate::storage::valkey::StoreError) -> Self {
        Self::Store(err.to_string())
    }
}

impl RoomExists for Store {
    async fn room_exists(&self, room_id: &str) -> Result<bool, RoomCheckError> {
        Ok(self
            .get(&crate::storage::valkey::keys::room_state(room_id))
            .await
            .map_err(RoomCheckError::from)?
            .is_some())
    }
}

/// Shared proxy state. Generic over the/backend traits so tests inject fakes
/// (fake clock/store, fake DNS, scripted upstream) with zero network.
#[derive(Clone, Debug)]
pub struct ProxyState<S, D, T, R, K, H> {
    /// Token mint/load backend (7 d sliding TTL).
    pub tokens: S,
    /// DNS for the SSRF re-resolve check.
    pub dns: D,
    /// Manual-redirect upstream transport.
    pub upstream: T,
    /// Room-existence check (T25 deletion plugs in here).
    pub rooms: R,
    /// Stale-upstream signal (T21/T25 run the real refresh).
    pub stale_hook: K,
    /// HLS rewrite (T21 [`ProxyHls`](super::hls::ProxyHls)).
    pub hls: H,
    /// `PROXY_ALLOW_PRIVATE_HOSTS` exemption list.
    pub allow: AllowList,
}

/// Serve one proxy request. `head_only` selects `HEAD` semantics (status +
/// headers, no body, and no JSON error bodies — parity with the old app).
#[allow(clippy::too_many_lines)]
pub async fn serve_proxy<S, D, T, R, K, H>(
    state: &ProxyState<S, D, T, R, K, H>,
    token: &str,
    head_only: bool,
    range: Option<String>,
) -> Response
where
    S: TokenStore,
    D: DnsLookup,
    T: UpstreamTransport,
    R: RoomExists,
    K: StaleRefreshHook,
    H: HlsRewrite,
{
    let payload = match state.tokens.token_get(token).await {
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
        match state.rooms.room_exists(room_id).await {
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

    if let Err(ssrf) = crate::media::url_safety::assert_public_http_url_resolved_with_allowlist(
        &payload.url,
        &state.dns,
        &state.allow,
    ) {
        tracing::warn!(reason = %ssrf, "media proxy blocked upstream");
        return error(StatusCode::FORBIDDEN, "Forbidden upstream", head_only);
    }

    // Sliding expiry: both keys live 7 d from every hit (PLAN §4).
    let url_hash = url_sha256_hex(&payload.url);
    if state
        .tokens
        .token_refresh(token, MEDIA_PROXY_TTL_SECS)
        .await
        .is_err()
        || state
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
        if super::mint::synthetic_body_has_raw_uri(body) {
            tracing::warn!("media proxy refused synthetic body with raw URI");
            return error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "proxy_body_invalid",
                head_only,
            );
        }
        let headers = playlist_headers(PLAYLIST_CONTENT_TYPE);
        return body_response(
            StatusCode::OK,
            headers,
            (!head_only).then(|| body.as_bytes().to_vec()),
        );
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
        if let Err(ssrf) = crate::media::url_safety::assert_public_http_url_resolved_with_allowlist(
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
        .map(|(_, value)| value.clone())
        .unwrap_or_default();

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
        return body_response(StatusCode::OK, headers, Some(body));
    }

    tracing::debug!(
        status = response.status,
        bytes = response.body.len(),
        "media proxy serve"
    );
    let status = StatusCode::from_u16(response.status).unwrap_or(StatusCode::BAD_GATEWAY);
    let headers = passthrough_headers(&response.headers, range.as_deref());
    body_response(status, headers, (!head_only).then_some(response.body))
}

/// JSON error for `GET`, bare status for `HEAD` (old-app parity).
fn error(status: StatusCode, message: &str, head_only: bool) -> Response {
    if head_only {
        return Response::builder()
            .status(status)
            .body(Body::empty())
            .expect("static error status builds");
    }
    let body = serde_json::json!({ "error": message }).to_string();
    Response::builder()
        .status(status)
        .header("content-type", "application/json")
        .body(Body::from(body))
        .expect("static error status builds")
}

fn body_response(status: StatusCode, headers: HeaderMap, body: Option<Vec<u8>>) -> Response {
    let mut builder = Response::builder().status(status);
    for (name, value) in &headers {
        builder = builder.header(name, value);
    }
    match body {
        Some(bytes) => builder
            .body(Body::from(bytes))
            .expect("proxy status builds"),
        None => builder.body(Body::empty()).expect("proxy status builds"),
    }
}

/// Axum handler behind [`super::routes::router`]; crate-visible so the
/// route constructors can live in their own module.
#[utoipa::path(
    method(get, head),
    path = "/api/media/proxy/{token}",
    params(("token" = String, Path, description = "Proxy token minted at join time")),
    responses(
        (status = 200, description = "Upstream bytes (full body or HLS playlist)", content_type = "application/octet-stream"),
        (status = 206, description = "Upstream byte range", content_type = "application/octet-stream"),
        (status = 404, description = "Unknown token or deleted room", body = serde_json::Value),
        (status = 409, description = "Signed upstream URL expired; refresh runs async", body = serde_json::Value),
        (status = 429, description = "Over the IP or per-token rate limit", body = serde_json::Value),
        (status = 500, description = "Store or upstream failure", body = serde_json::Value),
        (status = 502, description = "Upstream fetch failed", body = serde_json::Value)
    )
)]
pub(crate) async fn proxy_handler<S, D, T, R, K, H>(
    State(state): State<ProxyState<S, D, T, R, K, H>>,
    Path(token): Path<String>,
    method: Method,
    headers: HeaderMap,
) -> Response
where
    S: TokenStore,
    D: DnsLookup,
    T: UpstreamTransport,
    R: RoomExists,
    K: StaleRefreshHook,
    H: HlsRewrite,
    ProxyState<S, D, T, R, K, H>: Clone + Send + Sync + 'static,
    S: Clone + Send + Sync + 'static,
    D: Clone + Send + Sync + 'static,
    T: Clone + Send + Sync + 'static,
    R: Clone + Send + Sync + 'static,
    K: Clone + Send + Sync + 'static,
    H: Clone + Send + Sync + 'static,
{
    let range = headers
        .get("range")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    serve_proxy(&state, &token, method == Method::HEAD, range).await
}
