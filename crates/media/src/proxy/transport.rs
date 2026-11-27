//! Upstream transport for the media proxy.
//!
//! [`UpstreamTransport`] buffers one fetch without following redirects;
//! [`fetch_media`] runs the manual redirect loop and re-checks every hop
//! through the SSRF gate.
//! [`bakawatch_egress::dns::SystemDns`] resolves over the system resolver;
//! [`ReqwestUpstream`] is the production transport on a redirect-disabled
//! client built with an explicit egress proxy and no ambient proxy.

use bakawatch_egress::guard::AllowList;
use bakawatch_egress::guard::DnsLookup;
use bakawatch_store::repos::tokens::ProxyPayload;
use thiserror::Error;
use url::Url;

use super::headers::DEFAULT_FETCH_UA;

/// Maximum redirect hops per proxy request (1 hop).
const MAX_REDIRECT_HOPS: u8 = 1;

/// One upstream fetch: method, URL, and the forwarded headers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpstreamRequest {
    /// Target URL (already SSRF-checked).
    pub url: String,
    /// `true` for `HEAD`, `false` for `GET`.
    pub head: bool,
    /// `User-Agent` to send (payload UA or [`DEFAULT_FETCH_UA`]).
    pub user_agent: String,
    /// `Referer` to send, when the token carries one.
    pub referer: Option<String>,
    /// Client `Range` header, forwarded verbatim.
    pub range: Option<String>,
}

/// Buffered upstream response (redirects are handled by the caller, never
/// by the transport: the client must not auto-follow, so every hop passes
/// the SSRF re-check).
#[derive(Debug, Clone)]
pub struct UpstreamResponse {
    /// HTTP status code.
    pub status: u16,
    /// Raw response headers as `(name, value)` pairs.
    pub headers: Vec<(String, String)>,
    /// Full body (empty for `HEAD`).
    pub body: Vec<u8>,
}

/// Upstream fetch failures (transport-level: DNS, TCP, TLS, timeouts).
#[derive(Debug, Error)]
pub enum UpstreamError {
    /// The request could not be completed.
    #[error("upstream fetch failed: {0}")]
    Fetch(String),
}

/// Fetches one upstream request. Tests inject a fake; production uses
/// [`ReqwestUpstream`]. Must not follow redirects (see [`UpstreamResponse`]).
pub trait UpstreamTransport: Clone + Send + Sync {
    /// Fetch `request` and buffer the response.
    fn fetch(
        &self,
        request: UpstreamRequest,
    ) -> impl Future<Output = Result<UpstreamResponse, UpstreamError>> + Send;
}

/// Production [`UpstreamTransport`] on a redirect-disabled client.
///
/// Deviation from `build_upstream_client` (documented, deliberate): reqwest's
/// redirect policy is client-level, so the shared egress client (which
/// follows up to 10) cannot serve this endpoint — a manual single hop with
/// an SSRF re-check is required. Proxy handling is identical: the builder
/// comes from [`crate::upstream::egress_client_builder`], so ambient
/// `HTTP(S)_PROXY`/`NO_PROXY` (both cases) are disabled and the in-process
/// egress is the only proxy.
#[derive(Clone, Debug)]
pub struct ReqwestUpstream {
    client: reqwest::Client,
}

impl ReqwestUpstream {
    /// Build the manual-redirect egress client. Fails only when the TLS
    /// backend cannot initialize; route constructors surface the error.
    pub fn proxy_client() -> Result<reqwest::Client, reqwest::Error> {
        crate::upstream::egress_client_builder()?
            .redirect(reqwest::redirect::Policy::none())
            .build()
    }

    /// Transport over a fresh manual-redirect client.
    pub fn new() -> Result<Self, reqwest::Error> {
        Ok(Self {
            client: Self::proxy_client()?,
        })
    }
}

/// Log a buffered fetch.
fn log_fetched(status: u16, bytes: usize) {
    tracing::debug!(status = status, bytes = bytes, "proxy fetch");
}

/// Add the forwarded headers to `builder`.
fn apply_forwarded_headers(
    mut builder: reqwest::RequestBuilder,
    request: &UpstreamRequest,
) -> reqwest::RequestBuilder {
    builder = builder.header(reqwest::header::USER_AGENT, request.user_agent.as_str());
    if let Some(referer) = &request.referer {
        builder = builder.header(reqwest::header::REFERER, referer.as_str());
    }
    if let Some(range) = &request.range {
        builder = builder.header(reqwest::header::RANGE, range.as_str());
    }
    builder
}

/// Buffer the response headers as `(name, value)` pairs.
fn buffer_headers(headers: &reqwest::header::HeaderMap) -> Vec<(String, String)> {
    headers
        .iter()
        .map(|(name, value)| {
            (
                name.to_string(),
                value.to_str().unwrap_or_default().to_owned(),
            )
        })
        .collect()
}

impl UpstreamTransport for ReqwestUpstream {
    async fn fetch(&self, request: UpstreamRequest) -> Result<UpstreamResponse, UpstreamError> {
        // Host only: the URL carries token-bound media paths.
        let span = tracing::info_span!("proxy.fetch", upstream_host = %bakawatch_telemetry::redact::redact("url", &request.url), head = request.head);
        let _guard = span.enter();
        let builder = if request.head {
            self.client.head(&request.url)
        } else {
            self.client.get(&request.url)
        };
        let builder = apply_forwarded_headers(builder, &request);
        let response = builder
            .send()
            .await
            .map_err(|e| UpstreamError::Fetch(e.to_string()))?;
        let status = response.status().as_u16();
        let headers = buffer_headers(response.headers());
        let body = response
            .bytes()
            .await
            .map_err(|e| UpstreamError::Fetch(e.to_string()))?
            .to_vec();
        log_fetched(status, body.len());
        Ok(UpstreamResponse {
            status,
            headers,
            body,
        })
    }
}

/// One buffered fetch plus the URL that answered (the redirect chain's last
/// hop).
#[derive(Debug)]
pub(crate) struct FetchedMedia {
    /// Buffered status, headers, and body.
    pub response: UpstreamResponse,
    /// URL the final response came from.
    pub target: String,
}

/// Why fetching a proxy token's URL failed. The caller renders the HTTP
/// answer and the stable error code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FetchFailure {
    /// The request failed, or its redirect target could not be resolved.
    Upstream,
    /// The SSRF gate refused a redirect target.
    BlockedRedirect,
}

/// First header value matching `name` (case-insensitive).
pub(crate) fn header_value<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(header, _)| header.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
}

/// The request for `target` carrying the token's forwarded headers.
fn upstream_request(
    payload: &ProxyPayload,
    target: String,
    head_only: bool,
    range: Option<&str>,
) -> UpstreamRequest {
    UpstreamRequest {
        url: target,
        head: head_only,
        user_agent: payload
            .user_agent
            .clone()
            .unwrap_or_else(|| DEFAULT_FETCH_UA.to_owned()),
        referer: payload.referer.clone(),
        range: range.map(str::to_owned),
    }
}

/// The next redirect target, when `response` is a redirect that may be
/// followed: resolved against `target` and re-checked through the SSRF gate.
fn next_hop<D: DnsLookup>(
    dns: &D,
    allow: &AllowList,
    target: &str,
    response: &UpstreamResponse,
) -> Result<Option<String>, FetchFailure> {
    if !(300..400).contains(&response.status) {
        return Ok(None);
    }
    let Some(location) = header_value(&response.headers, "location") else {
        return Ok(None);
    };
    let Ok(redirected) = Url::parse(target).and_then(|base| base.join(location)) else {
        return Err(FetchFailure::Upstream);
    };
    let redirected = redirected.to_string();
    if let Err(ssrf) = bakawatch_egress::guard::assert_public_http_url_resolved_with_allowlist(
        &redirected,
        dns,
        allow,
    ) {
        tracing::warn!(reason = %ssrf, "media proxy blocked redirect");
        return Err(FetchFailure::BlockedRedirect);
    }
    Ok(Some(redirected))
}

/// Fetch the token's URL, following at most one manual redirect (each hop
/// re-checked through the SSRF gate).
pub(crate) async fn fetch_media<T: UpstreamTransport, D: DnsLookup>(
    upstream: &T,
    dns: &D,
    allow: &AllowList,
    payload: &ProxyPayload,
    head_only: bool,
    range: Option<&str>,
) -> Result<FetchedMedia, FetchFailure> {
    let mut target = payload.url.clone();
    let request = upstream_request(payload, target.clone(), head_only, range);
    let mut response = match upstream.fetch(request).await {
        Ok(response) => response,
        Err(e) => {
            e.log_upstream_fetch_failed();
            return Err(FetchFailure::Upstream);
        }
    };
    // Manual redirect: one hop max, re-checked through the SSRF gate.
    for _ in 0..MAX_REDIRECT_HOPS {
        let Some(location) = next_hop(dns, allow, &target, &response)? else {
            break;
        };
        target = location;
        let follow = upstream_request(payload, target.clone(), head_only, range);
        response = match upstream.fetch(follow).await {
            Ok(response) => response,
            Err(e) => {
                e.log_redirect_fetch_failed();
                return Err(FetchFailure::Upstream);
            }
        };
    }
    Ok(FetchedMedia { response, target })
}

impl UpstreamError {
    /// Log a failed initial upstream fetch.
    fn log_upstream_fetch_failed(&self) {
        tracing::warn!(error = %self, "media proxy upstream fetch failed");
    }
}

impl UpstreamError {
    /// Log a failed redirect fetch.
    fn log_redirect_fetch_failed(&self) {
        tracing::warn!(error = %self, "media proxy redirect fetch failed");
    }
}
