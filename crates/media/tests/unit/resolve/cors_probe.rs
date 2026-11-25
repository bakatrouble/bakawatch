use bakawatch_media::resolve::cors_probe::*;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

struct FakeTransport {
    head: Option<ProbeResponse>,
    get: Option<ProbeResponse>,
    calls: Arc<AtomicUsize>,
}

impl FakeTransport {
    fn new(head: Option<ProbeResponse>, get: Option<ProbeResponse>) -> (Self, Arc<AtomicUsize>) {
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
    let (transport, _) = FakeTransport::new(Some(response(200, None)), Some(response(200, None)));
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
