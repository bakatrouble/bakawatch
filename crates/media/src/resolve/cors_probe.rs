//! CORS probe for upstream playback (T19).
//!
//! A synthetic `Origin` request, HEAD+Range first with a tiny GET-Range
//! first with a tiny GET-Range fallback, requiring a real ACAO match (`*` or
//! the exact probe origin). Transport goes through `upstream_buffered_client()`
//! (buffered probe bodies take the 30 s total timeout on top of the 5 s
//! connect timeout) so proxy-only hosts work; results are cached in memory
//! only (60 s TTL).
//!
//! Tests inject a fake [`ProbeTransport`]; no network in tests.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use tokio::sync::Mutex;

use crate::upstream::upstream_buffered_client;

/// Origin sent on probe requests. The value is arbitrary but fixed so ACAO
/// matching is deterministic.
pub const PROBE_ORIGIN: &str = "https://playback.bakawatch.local";

/// Probe request budget per HTTP verb (4 s).
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(4);

/// In-memory cache TTL for probe verdicts. Process-local only, never Valkey.
const CACHE_TTL: Duration = Duration::from_secs(60);

/// Upstream reachability for browser playback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Reachable with a usable ACAO header: play direct.
    Allowed,
    /// Reachable but no usable ACAO: relay.
    Blocked,
    /// Refused or unusable even through the relay path's lens: fail resolve.
    Unreachable,
}

/// HTTP verb used for one probe attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeMethod {
    Head,
    Get,
}

/// Minimal response surface the classifier needs.
#[derive(Debug, Clone)]
pub struct ProbeResponse {
    /// HTTP status code.
    pub status: u16,
    /// Raw `access-control-allow-origin` header value, when present.
    pub allow_origin: Option<String>,
    /// Raw `content-type` header value, when present. Used by the generic
    /// direct-link check; the CORS verdict ignores it.
    pub content_type: Option<String>,
}

/// Fetch one probe request. The real implementation uses
/// `upstream_buffered_client()`; tests use a scripted fake.
pub trait ProbeTransport {
    /// Perform one probe request; `None` on transport failure (timeout, DNS).
    fn fetch(
        &self,
        method: ProbeMethod,
        url: &str,
    ) -> impl std::future::Future<Output = Option<ProbeResponse>> + Send;
}

/// [`ProbeTransport`] over `upstream_buffered_client()`.
pub struct ReqwestTransport {
    client: reqwest::Client,
}

impl ReqwestTransport {
    /// Build from the shared buffered media egress client (proxy env
    /// honored by reqwest). Fails only when the TLS backend cannot
    /// initialize.
    pub fn with_upstream() -> Result<Self, reqwest::Error> {
        Ok(Self {
            client: upstream_buffered_client()?,
        })
    }
}

impl ProbeTransport for ReqwestTransport {
    async fn fetch(&self, method: ProbeMethod, url: &str) -> Option<ProbeResponse> {
        let builder = match method {
            ProbeMethod::Head => self.client.head(url),
            ProbeMethod::Get => self.client.get(url),
        };
        let response = tokio::time::timeout(
            PROBE_TIMEOUT,
            builder
                .header("Origin", PROBE_ORIGIN)
                .header("Range", "bytes=0-1")
                .send(),
        )
        .await
        .ok()?
        .ok()?;
        let status = response.status().as_u16();
        let allow_origin = response
            .headers()
            .get("access-control-allow-origin")
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        let content_type = response
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        // Drain a tiny GET body so the connection can be reused.
        if method == ProbeMethod::Get {
            let _ = response.bytes().await;
        }
        Some(ProbeResponse {
            status,
            allow_origin,
            content_type,
        })
    }
}

/// True only for `*` or the exact probe origin (never a substring match).
#[must_use]
pub fn acao_allows_browser_playback(allow_origin: Option<&str>) -> bool {
    let Some(value) = allow_origin else {
        return false;
    };
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("null") {
        return false;
    }
    trimmed == "*" || trimmed == PROBE_ORIGIN
}

fn is_unreachable_status(status: u16) -> bool {
    matches!(status, 401 | 403 | 404 | 410) || status >= 500
}

fn is_success_status(status: u16) -> bool {
    matches!(status, 200 | 206 | 304)
}

/// Classify one probe response. `None` means "try the other verb".
fn classify(response: Option<&ProbeResponse>) -> Option<Verdict> {
    let response = response?;
    if matches!(response.status, 405 | 501) {
        return None;
    }
    if is_unreachable_status(response.status) {
        return Some(Verdict::Unreachable);
    }
    if !is_success_status(response.status) {
        return None;
    }
    if acao_allows_browser_playback(response.allow_origin.as_deref()) {
        return Some(Verdict::Allowed);
    }
    // Success without ACAO: HEAD is inconclusive (many CDNs attach CORS on
    // GET only); GET without ACAO is blocked.
    None
}

/// CORS prober with a process-local verdict cache.
pub struct CorsProbe<T: ProbeTransport> {
    transport: T,
    cache: Mutex<HashMap<String, (Instant, Verdict)>>,
}

impl<T: ProbeTransport> CorsProbe<T> {
    /// Create a prober over the given transport.
    pub fn new(transport: T) -> Self {
        Self {
            transport,
            cache: Mutex::new(HashMap::new()),
        }
    }

    /// Probe `url`, returning the cached verdict when fresh. Pure network
    /// failures after a successful HEAD read as blocked (reachable enough to
    /// relay), otherwise unreachable.
    pub async fn probe(&self, url: &str) -> Verdict {
        if let Some(verdict) = self.cached(url).await {
            return verdict;
        }
        let verdict = self.probe_fresh(url).await;
        self.cache
            .lock()
            .await
            .insert(url.to_owned(), (Instant::now(), verdict));
        verdict
    }

    /// The `Content-Type` `url` is served with, from the same probed transport
    /// as [`CorsProbe::probe`] (HEAD, then GET when HEAD is inconclusive).
    /// `None` when no attempt got a success status or the header was absent;
    /// callers treat that as inconclusive, not as a media type.
    pub async fn content_type(&self, url: &str) -> Option<String> {
        for method in [ProbeMethod::Head, ProbeMethod::Get] {
            let Some(response) = self.transport.fetch(method, url).await else {
                continue;
            };
            if is_success_status(response.status)
                && let Some(content_type) = response.content_type
            {
                return Some(content_type);
            }
        }
        None
    }

    async fn cached(&self, url: &str) -> Option<Verdict> {
        let cache = self.cache.lock().await;
        let (at, verdict) = cache.get(url)?;
        (*at + CACHE_TTL > Instant::now()).then_some(*verdict)
    }

    async fn probe_fresh(&self, url: &str) -> Verdict {
        let head = self.transport.fetch(ProbeMethod::Head, url).await;
        if let Some(verdict) = classify(head.as_ref()) {
            return verdict;
        }
        let head_ok = head.as_ref().is_some_and(|r| is_success_status(r.status));

        let get = self.transport.fetch(ProbeMethod::Get, url).await;
        let Some(get) = get else {
            return if head_ok {
                Verdict::Blocked
            } else {
                Verdict::Unreachable
            };
        };
        if let Some(verdict) = classify(Some(&get)) {
            return verdict;
        }
        if is_success_status(get.status) {
            return Verdict::Blocked;
        }
        if head_ok {
            Verdict::Blocked
        } else {
            Verdict::Unreachable
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct FakeTransport {
        head: Option<ProbeResponse>,
        get: Option<ProbeResponse>,
        calls: Arc<AtomicUsize>,
    }

    impl FakeTransport {
        fn new(
            head: Option<ProbeResponse>,
            get: Option<ProbeResponse>,
        ) -> (Self, Arc<AtomicUsize>) {
            let calls = Arc::new(AtomicUsize::new(0));
            (
                Self {
                    head,
                    get,
                    calls: calls.clone(),
                },
                calls,
            )
        }
    }

    #[allow(
        clippy::unused_async_trait_impl,
        reason = "fake of an async trait for hermetic tests; nothing to await."
    )]
    impl ProbeTransport for FakeTransport {
        async fn fetch(&self, method: ProbeMethod, _url: &str) -> Option<ProbeResponse> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            match method {
                ProbeMethod::Head => self.head.clone(),
                ProbeMethod::Get => self.get.clone(),
            }
        }
    }

    fn response(status: u16, acao: Option<&str>) -> ProbeResponse {
        ProbeResponse {
            status,
            allow_origin: acao.map(str::to_owned),
            content_type: None,
        }
    }

    #[test]
    fn acao_matching_is_exact() {
        assert!(acao_allows_browser_playback(Some("*")));
        assert!(acao_allows_browser_playback(Some(PROBE_ORIGIN)));
        assert!(!acao_allows_browser_playback(None));
        assert!(!acao_allows_browser_playback(Some("null")));
        // Substring of the origin must not match.
        assert!(!acao_allows_browser_playback(Some(
            "https://playback.bakawatch.local.evil.com"
        )));
    }

    #[tokio::test]
    async fn head_with_acao_is_allowed() {
        let (transport, _) = FakeTransport::new(Some(response(200, Some("*"))), None);
        let probe = CorsProbe::new(transport);
        assert_eq!(
            probe.probe("https://cdn.example/v.mp4").await,
            Verdict::Allowed
        );
    }

    #[tokio::test]
    async fn head_without_acao_falls_back_to_get() {
        let (transport, calls) = FakeTransport::new(
            Some(response(200, None)),
            Some(response(206, Some(PROBE_ORIGIN))),
        );
        let probe = CorsProbe::new(transport);
        assert_eq!(
            probe.probe("https://cdn.example/v.mp4").await,
            Verdict::Allowed
        );
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn success_without_acao_on_both_verbs_is_blocked() {
        let (transport, _) =
            FakeTransport::new(Some(response(200, None)), Some(response(200, None)));
        let probe = CorsProbe::new(transport);
        assert_eq!(
            probe.probe("https://cdn.example/v.mp4").await,
            Verdict::Blocked
        );
    }

    #[tokio::test]
    async fn error_status_is_unreachable() {
        let (transport, _) = FakeTransport::new(Some(response(403, Some("*"))), None);
        let probe = CorsProbe::new(transport);
        assert_eq!(
            probe.probe("https://cdn.example/v.mp4").await,
            Verdict::Unreachable
        );
    }

    #[tokio::test]
    async fn method_not_allowed_retries_with_get() {
        let (transport, _) =
            FakeTransport::new(Some(response(405, None)), Some(response(206, Some("*"))));
        let probe = CorsProbe::new(transport);
        assert_eq!(
            probe.probe("https://cdn.example/v.mp4").await,
            Verdict::Allowed
        );
    }

    #[tokio::test]
    async fn verdict_is_cached_in_memory() {
        let (transport, calls) = FakeTransport::new(Some(response(200, Some("*"))), None);
        let probe = CorsProbe::new(transport);
        let url = "https://cdn.example/cached.mp4";
        assert_eq!(probe.probe(url).await, Verdict::Allowed);
        assert_eq!(probe.probe(url).await, Verdict::Allowed);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }
}
