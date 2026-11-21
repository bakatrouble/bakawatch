//! `GET`/`HEAD /api/media/proxy/{token}` through the public route:
//! gating, redirects, 409s, and response headers (mirrors the first half of
//! the former `src/media/proxy/tests/handler.rs`, now driven via `oneshot`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented
)]
// Test-only crate: tests fail loudly on bugs instead of threading typed
// errors everywhere (see `Cargo.toml [lints]`).

use std::collections::VecDeque;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, Request, StatusCode};
use tower::ServiceExt;

use bakasync::media::proxy::{
    HlsRewrite, HlsRewriteOutcome, MemoryTokenStore, MintMeta, ProxyPayload, ProxyState,
    RoomCheckError, RoomExists, StaleRefreshHook, UpstreamRequest, UpstreamResponse,
    UpstreamTransport, mint_or_reuse,
};
use bakasync::media::url_safety::AllowList;
use bakasync::media::url_safety::dns::{DnsLookup, DnsLookupError};
use bakasync::storage::valkey::conn::MEDIA_PROXY_TTL_SECS;

#[derive(Clone, Default)]
struct FakeDns;

impl DnsLookup for FakeDns {
    fn lookup(&self, hostname: &str) -> Result<Vec<IpAddr>, DnsLookupError> {
        match hostname {
            "cdn.example" | "anchor.example" => Ok(vec!["93.184.216.34".parse().unwrap()]),
            "evil.internal" => Ok(vec!["10.0.0.5".parse().unwrap()]),
            _ => Err(DnsLookupError::Failed(hostname.to_owned())),
        }
    }
}

#[derive(Clone, Default)]
struct FakeTransport {
    script: Arc<Mutex<VecDeque<Result<UpstreamResponse, String>>>>,
    seen: Arc<Mutex<Vec<UpstreamRequest>>>,
}

impl FakeTransport {
    fn push(&self, response: UpstreamResponse) {
        self.script
            .lock()
            .expect("script lock")
            .push_back(Ok(response));
    }

    fn seen(&self) -> Vec<UpstreamRequest> {
        self.seen.lock().expect("seen lock").clone()
    }
}

impl UpstreamTransport for FakeTransport {
    async fn fetch(
        &self,
        request: UpstreamRequest,
    ) -> Result<UpstreamResponse, bakasync::media::proxy::UpstreamError> {
        self.seen.lock().expect("seen lock").push(request);
        self.script
            .lock()
            .expect("script lock")
            .pop_front()
            .expect("scripted upstream response")
            .map_err(bakasync::media::proxy::UpstreamError::Fetch)
    }
}

#[derive(Clone)]
struct FakeRooms {
    exists: bool,
    fail: bool,
}

impl RoomExists for FakeRooms {
    async fn room_exists(&self, _room_id: &str) -> Result<bool, RoomCheckError> {
        if self.fail {
            return Err(RoomCheckError::Store("down".to_owned()));
        }
        Ok(self.exists)
    }
}

#[derive(Clone, Default)]
struct RecordingStaleHook {
    calls: Arc<Mutex<Vec<ProxyPayload>>>,
}

impl StaleRefreshHook for RecordingStaleHook {
    async fn on_stale_upstream(&self, payload: &ProxyPayload) {
        self.calls.lock().expect("calls lock").push(payload.clone());
    }
}

#[derive(Clone)]
enum FakeHls {
    Passthrough,
}

impl HlsRewrite for FakeHls {
    async fn rewrite_playlist(
        &self,
        _body: Vec<u8>,
        _content_type: String,
        _target_url: String,
        _payload: ProxyPayload,
    ) -> HlsRewriteOutcome {
        HlsRewriteOutcome::Passthrough
    }
}

type TestState =
    ProxyState<MemoryTokenStore, FakeDns, FakeTransport, FakeRooms, RecordingStaleHook, FakeHls>;

struct Fixture {
    state: TestState,
    transport: FakeTransport,
    stale: RecordingStaleHook,
    store: MemoryTokenStore,
}

fn fixture() -> Fixture {
    let store = MemoryTokenStore::with_clock(10_000);
    let transport = FakeTransport::default();
    let stale = RecordingStaleHook::default();
    let state = ProxyState {
        tokens: store.clone(),
        dns: FakeDns,
        upstream: transport.clone(),
        rooms: FakeRooms {
            exists: true,
            fail: false,
        },
        stale_hook: stale.clone(),
        hls: FakeHls::Passthrough,
        allow: AllowList::empty(),
    };
    Fixture {
        state,
        transport,
        stale,
        store,
    }
}

fn ok(body: &[u8]) -> UpstreamResponse {
    UpstreamResponse {
        status: 200,
        headers: vec![
            ("content-type".to_owned(), "video/mp4".to_owned()),
            ("content-length".to_owned(), body.len().to_string()),
            ("etag".to_owned(), "\"v1\"".to_owned()),
            (
                "last-modified".to_owned(),
                "Tue, 01 Jan 2025 00:00:00 GMT".to_owned(),
            ),
            ("set-cookie".to_owned(), "sess=1".to_owned()),
        ],
        body: body.to_vec(),
    }
}

async fn mint(state: &TestState, meta: MintMeta) -> String {
    mint_or_reuse(
        &state.tokens,
        &state.dns,
        &state.allow,
        "https://cdn.example/v.mp4",
        meta,
        10_000_000,
    )
    .await
    .expect("mint")
}

async fn fetch(
    state: TestState,
    token: &str,
    head: bool,
    range: Option<&str>,
) -> (StatusCode, HeaderMap, Vec<u8>) {
    let app = bakasync::media::proxy::routes::router(
        state,
        bakasync::api::rest::proxy::proxy_error_response,
    );
    let mut builder = Request::builder()
        .method(if head { "HEAD" } else { "GET" })
        .uri(format!("/api/media/proxy/{token}"));
    if let Some(range) = range {
        builder = builder.header("range", range);
    }
    let mut req = builder.body(Body::empty()).unwrap();
    req.extensions_mut()
        .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 5000))));
    let response = app.oneshot(req).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body reads")
        .to_vec();
    (status, headers, bytes)
}

/// Assert an RFC 9457 problem body: the `type` URN and the `error` code.
fn assert_problem(body: &[u8], code: &str, error: &str) {
    let value: serde_json::Value = serde_json::from_slice(body).expect("problem JSON");
    assert_eq!(value["type"], format!("bakasync:problem:{code}"));
    assert_eq!(value["error"], error);
}

#[tokio::test]
async fn missing_token_is_404_with_json_for_get_and_empty_for_head() {
    let f = fixture();
    let (status, _, body) = fetch(f.state.clone(), "nope", false, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_problem(&body, "Proxy%20token%20expired", "Proxy token expired");
    let (status, _, body) = fetch(f.state, "nope", true, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(body.is_empty());
}

#[tokio::test]
async fn deleted_room_rejects_its_tokens_with_404() {
    let f = fixture();
    let token = mint(
        &f.state,
        MintMeta {
            room_id: Some("gone".to_owned()),
            ..Default::default()
        },
    )
    .await;
    let mut denied = f.state.clone();
    denied.rooms = FakeRooms {
        exists: false,
        fail: false,
    };
    let (status, _, _) = fetch(denied, &token, false, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(
        f.transport.seen().is_empty(),
        "no upstream fetch after room rejection"
    );
}

#[tokio::test]
async fn room_check_failure_is_fail_closed_500() {
    let f = fixture();
    let token = mint(
        &f.state,
        MintMeta {
            room_id: Some("r".to_owned()),
            ..Default::default()
        },
    )
    .await;
    let mut broken = f.state.clone();
    broken.rooms = FakeRooms {
        exists: true,
        fail: true,
    };
    let (status, _, _) = fetch(broken, &token, false, None).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
}

#[tokio::test]
async fn ssrf_recheck_blocks_a_private_redirect_target() {
    let f = fixture();
    let token = mint(&f.state, MintMeta::default()).await;
    f.transport.push(UpstreamResponse {
        status: 302,
        headers: vec![("location".to_owned(), "http://evil.internal/x".to_owned())],
        body: vec![],
    });
    let (status, _, body) = fetch(f.state.clone(), &token, false, None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_problem(&body, "Forbidden%20redirect", "Forbidden redirect");
    assert_eq!(f.transport.seen().len(), 1, "private hop is never fetched");
}

#[tokio::test]
async fn public_redirect_is_followed_once() {
    let f = fixture();
    let token = mint(&f.state, MintMeta::default()).await;
    f.transport.push(UpstreamResponse {
        status: 302,
        headers: vec![(
            "location".to_owned(),
            "https://cdn.example/other.mp4".to_owned(),
        )],
        body: vec![],
    });
    f.transport.push(ok(b"data"));
    let (status, _, body) = fetch(f.state.clone(), &token, false, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, b"data");
    let seen = f.transport.seen();
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[1].url, "https://cdn.example/other.mp4");
}

#[tokio::test]
async fn stale_upstream_maps_to_409_and_fires_the_hook() {
    for status in [401u16, 403] {
        let f = fixture();
        let token = mint(&f.state, MintMeta::default()).await;
        f.transport.push(UpstreamResponse {
            status,
            headers: vec![],
            body: vec![],
        });
        let (got, _, body) = fetch(f.state.clone(), &token, false, None).await;
        assert_eq!(got, StatusCode::CONFLICT, "upstream {status}");
        assert_problem(&body, "upstream_expired", "upstream_expired");
        let calls = f.stale.calls.lock().expect("calls lock");
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].url, "https://cdn.example/v.mp4");
    }
}

#[tokio::test]
async fn successful_get_passes_headers_through_and_forwards_fetch_meta() {
    let f = fixture();
    let token = mint(
        &f.state,
        MintMeta {
            referer: Some("https://app.example/".to_owned()),
            ..Default::default()
        },
    )
    .await;
    f.transport.push(ok(b"bytes"));
    let (status, headers, body) = fetch(f.state.clone(), &token, false, Some("bytes=0-4")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, b"bytes");
    assert_eq!(headers["content-type"], "video/mp4");
    assert_eq!(headers["content-length"], "5");
    assert_eq!(headers["etag"], "\"v1\"");
    assert_eq!(headers["last-modified"], "Tue, 01 Jan 2025 00:00:00 GMT");
    assert_eq!(headers["access-control-allow-origin"], "*");
    assert_eq!(headers["cache-control"], "private, no-store");
    assert!(headers.get("set-cookie").is_none());
    let seen = f.transport.seen();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].range.as_deref(), Some("bytes=0-4"));
    assert_eq!(seen[0].referer.as_deref(), Some("https://app.example/"));
    assert!(!seen[0].head);
    assert!(
        seen[0].user_agent.contains("Mozilla/5.0"),
        "default UA stamped"
    );
}

#[tokio::test]
async fn full_get_allows_private_sixty_second_cache() {
    let f = fixture();
    let token = mint(&f.state, MintMeta::default()).await;
    f.transport.push(ok(b"bytes"));
    let (_, headers, _) = fetch(f.state, &token, false, None).await;
    assert_eq!(
        headers["cache-control"],
        "private, max-age=60, no-transform"
    );
}

#[tokio::test]
async fn head_returns_headers_without_body() {
    let f = fixture();
    let token = mint(&f.state, MintMeta::default()).await;
    f.transport.push(UpstreamResponse {
        status: 200,
        headers: vec![
            ("content-type".to_owned(), "video/mp4".to_owned()),
            ("content-length".to_owned(), "999".to_owned()),
        ],
        body: vec![],
    });
    let (status, headers, body) = fetch(f.state.clone(), &token, true, None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.is_empty());
    assert_eq!(headers["content-length"], "999");
    assert!(f.transport.seen()[0].head);
}

#[tokio::test]
async fn successful_hit_slides_both_ttls() {
    let f = fixture();
    let token = mint(&f.state, MintMeta::default()).await;
    f.store.advance(100);
    f.transport.push(ok(b"x"));
    let (status, _, _) = fetch(f.state.clone(), &token, false, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        f.store.token_expires_at(&token),
        Some(10_100 + MEDIA_PROXY_TTL_SECS),
        "token TTL slides on hit"
    );
    // The by-url index slid too: the same token is still deduped afterwards.
    f.store.advance(MEDIA_PROXY_TTL_SECS - 200);
    let again = mint(&f.state, MintMeta::default()).await;
    assert_eq!(again, token);
}
