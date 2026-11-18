//! Upstream transport for the media proxy (T20).
//!
//! [`UpstreamTransport`] buffers one fetch without following redirects;
//! the handler re-checks every hop through the SSRF gate. [`SystemDns`]
//! resolves over the system resolver; [`ReqwestUpstream`] is the
//! production transport on a redirect-disabled client.

use std::net::IpAddr;

use thiserror::Error;

use crate::media::url_safety::dns::{DnsLookup, DnsLookupError};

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

/// Production [`DnsLookup`] over the system resolver (`ToSocketAddrs`, port
/// 443 is only a dial placeholder — no connection is made). Literal IPs
/// never reach this: the SSRF gate checks them synchronously first.
#[derive(Clone, Debug, Default)]
pub struct SystemDns;

impl DnsLookup for SystemDns {
    fn lookup(&self, hostname: &str) -> Result<Vec<IpAddr>, DnsLookupError> {
        use std::net::ToSocketAddrs as _;
        let mut addrs: Vec<IpAddr> = format!("{hostname}:443")
            .to_socket_addrs()
            .map_err(|_| DnsLookupError::Failed(hostname.to_owned()))?
            .map(|sock| sock.ip())
            .collect();
        addrs.sort();
        addrs.dedup();
        if addrs.is_empty() {
            return Err(DnsLookupError::NoAddresses(hostname.to_owned()));
        }
        Ok(addrs)
    }
}

/// Production [`UpstreamTransport`] on a redirect-disabled client.
///
/// Deviation from `upstream_client()` (documented, deliberate): reqwest's
/// redirect policy is client-level, so the shared egress client (which
/// follows up to 10) cannot serve this endpoint — PLAN §2.2 requires a
/// manual single hop with an SSRF re-check. Env-proxy handling is identical:
/// the builder's default `auto_sys_proxy` reads `HTTP(S)_PROXY`/`NO_PROXY`
/// (both cases) exactly like [`crate::media::upstream::upstream_client`].
#[derive(Clone, Debug)]
pub struct ReqwestUpstream {
    client: reqwest::Client,
}

impl ReqwestUpstream {
    /// Build the manual-redirect egress client.
    #[must_use]
    pub fn proxy_client() -> reqwest::Client {
        reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("manual-redirect reqwest client builds with rustls")
    }

    /// Transport over a fresh manual-redirect client.
    #[must_use]
    pub fn new() -> Self {
        Self {
            client: Self::proxy_client(),
        }
    }
}

impl Default for ReqwestUpstream {
    fn default() -> Self {
        Self::new()
    }
}

impl UpstreamTransport for ReqwestUpstream {
    async fn fetch(&self, request: UpstreamRequest) -> Result<UpstreamResponse, UpstreamError> {
        // Host only: the URL carries token-bound media paths.
        let span = tracing::info_span!("proxy.fetch", upstream_host = %crate::telemetry::redact("url", &request.url), head = request.head);
        let _guard = span.enter();
        let mut builder = if request.head {
            self.client.head(&request.url)
        } else {
            self.client.get(&request.url)
        };
        builder = builder.header(reqwest::header::USER_AGENT, request.user_agent);
        if let Some(referer) = &request.referer {
            builder = builder.header(reqwest::header::REFERER, referer);
        }
        if let Some(range) = &request.range {
            builder = builder.header(reqwest::header::RANGE, range);
        }
        let response = builder
            .send()
            .await
            .map_err(|e| UpstreamError::Fetch(e.to_string()))?;
        let status = response.status().as_u16();
        let headers = response
            .headers()
            .iter()
            .map(|(name, value)| {
                (
                    name.to_string(),
                    value.to_str().unwrap_or_default().to_owned(),
                )
            })
            .collect();
        let body = response
            .bytes()
            .await
            .map_err(|e| UpstreamError::Fetch(e.to_string()))?
            .to_vec();
        tracing::debug!(status = status, bytes = body.len(), "proxy fetch");
        Ok(UpstreamResponse {
            status,
            headers,
            body,
        })
    }
}
