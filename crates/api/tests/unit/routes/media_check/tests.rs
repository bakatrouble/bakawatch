//! Handler tests with fakes: no network, no yt-dlp binary.

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use axum::body::Body;
use axum::extract::ConnectInfo;
use http::{Request, StatusCode};
use tower::ServiceExt as _;

use bakawatch_api::routes::media::check::router;
use bakawatch_egress::guard::AllowList;
use bakawatch_egress::guard::{DnsLookup, DnsLookupError};
use bakawatch_media::resolve::check::{CheckDeps as MediaCheckDeps, normalize_check_url};
use bakawatch_media::resolve::cors_probe::{CorsProbe, ProbeMethod, ProbeResponse, ProbeTransport};
use bakawatch_media::resolve::{ExtractFailure, Extractor};
use bakawatch_media::ytdlp::VideoInfo;
use bakawatch_schema::http::media::MEDIA_CHECK_URL_MAX_BYTES;

#[derive(Clone)]
struct FakeDns;

impl DnsLookup for FakeDns {
    fn lookup(&self, hostname: &str) -> Result<Vec<IpAddr>, DnsLookupError> {
        if hostname == "private.test" {
            return Ok(vec!["10.9.9.9".parse().unwrap()]);
        }
        Ok(vec!["93.184.216.34".parse().unwrap()])
    }
}

#[derive(Clone)]
struct FakeExtractor;

#[allow(
    clippy::unused_async_trait_impl,
    reason = "fake of an async trait for hermetic tests; nothing to await."
)]
impl Extractor for FakeExtractor {
    async fn extract(
        &self,
        _url: &str,
        _format_args: &[String],
    ) -> Result<VideoInfo, ExtractFailure> {
        Err(ExtractFailure("must not run for native URLs".to_owned()))
    }
}

#[derive(Clone)]
struct FakeProbe;

#[allow(
    clippy::unused_async_trait_impl,
    reason = "fake of an async trait for hermetic tests; nothing to await."
)]
impl ProbeTransport for FakeProbe {
    async fn fetch(&self, _method: ProbeMethod, _url: &str) -> Option<ProbeResponse> {
        None
    }
}

fn deps() -> MediaCheckDeps<FakeExtractor, FakeProbe, FakeDns> {
    MediaCheckDeps {
        extractor: FakeExtractor,
        cors: Arc::new(CorsProbe::new(FakeProbe)),
        dns: FakeDns,
        allow: AllowList::empty(),
        jellyfin: Vec::new(),
    }
}

fn post_check(ip: &str, body: &serde_json::Value) -> Request<Body> {
    let mut req = Request::builder()
        .method("POST")
        .uri("/media/check")
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let addr: SocketAddr = format!("{ip}:4433").parse().unwrap();
    req.extensions_mut().insert(ConnectInfo(addr));
    req
}

async fn json_body(response: axum::response::Response) -> serde_json::Value {
    let bytes = axum::body::to_bytes(response.into_body(), 64 * 1024)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

#[test]
fn bare_host_gets_https_prefix() {
    assert_eq!(
        normalize_check_url("example.com/v.mp4"),
        Some("https://example.com/v.mp4".to_owned())
    );
    assert_eq!(
        normalize_check_url("http://example.com/v.mp4"),
        Some("http://example.com/v.mp4".to_owned())
    );
    assert_eq!(normalize_check_url("   "), None);
}

#[tokio::test]
async fn youtube_check_goes_through_ytdlp() {
    // YouTube always resolves through yt-dlp now; the fake extractor fails, so
    // the check reports not playable and never claims a native fast path.
    let response = router(deps())
        .oneshot(post_check(
            "192.0.2.1",
            &serde_json::json!({"url": "https://www.youtube.com/watch?v=abc123"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = json_body(response).await;
    assert_eq!(body["playable"], false);
    assert_eq!(body["url"], "https://www.youtube.com/watch?v=abc123");
    assert!(body["failureReason"].is_string());
    assert!(body["message"].is_string());
}

#[tokio::test]
async fn bare_host_is_normalized() {
    let response = router(deps())
        .oneshot(post_check(
            "192.0.2.2",
            &serde_json::json!({"url": "youtube.com/watch?v=abc123"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = json_body(response).await;
    assert_eq!(body["url"], "https://youtube.com/watch?v=abc123");
}

#[tokio::test]
async fn private_host_is_playable_false_with_failure_reason() {
    let response = router(deps())
        .oneshot(post_check(
            "192.0.2.3",
            &serde_json::json!({"url": "http://192.168.1.10/video.mp4"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = json_body(response).await;
    assert_eq!(body["playable"], false);
    assert_eq!(body["failureReason"], "source_unreachable");
    assert!(body["message"].is_string());
}

#[tokio::test]
async fn invalid_body_is_refused_by_the_json_extractor() {
    // A `url` of the wrong JSON type never reaches the handler: axum's
    // shape rejection (422) answers it.
    let response = router(deps())
        .oneshot(post_check("192.0.2.4", &serde_json::json!({"url": 42})))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);

    let response = router(deps())
        .oneshot(post_check(
            "192.0.2.4",
            &serde_json::json!({"url": "not a url at all ***"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn overlong_url_is_rejected_with_400() {
    // One byte over the bound is a 400; exactly at the bound still parses
    // (the fakes answer it without touching the network).
    let over = format!("https://example.com/{}", "x".repeat(2029));
    assert_eq!(over.len(), MEDIA_CHECK_URL_MAX_BYTES + 1);
    let response = router(deps())
        .oneshot(post_check("192.0.2.5", &serde_json::json!({"url": over})))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    let at_bound = format!("https://example.com/{}", "x".repeat(2028));
    assert_eq!(at_bound.len(), MEDIA_CHECK_URL_MAX_BYTES);
    let response = router(deps())
        .oneshot(post_check(
            "192.0.2.5",
            &serde_json::json!({"url": at_bound}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn rate_limit_returns_429_after_burst_from_one_ip() {
    let app = router(deps());
    for _ in 0..bakawatch_ratelimit::http::MEDIA_CHECK_BURST {
        let response = app
            .clone()
            .oneshot(post_check(
                "192.0.2.9",
                &serde_json::json!({"url": "https://www.youtube.com/watch?v=abc123"}),
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
    }
    let response = app
        .oneshot(post_check(
            "192.0.2.9",
            &serde_json::json!({"url": "https://www.youtube.com/watch?v=abc123"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
}
