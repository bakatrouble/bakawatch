//! HLS proxy responses through the public route (mirrors the HLS half
//! of the former `src/media/proxy/tests/handler.rs` plus the
//! serve-rewritten test from `hls.rs`, now driven via `oneshot`).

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

use bakawatch_media::proxy::mint::{mint_or_reuse, mint_synthetic_playlist};
use bakawatch_media::proxy::{
    HlsRewrite, HlsRewriteOutcome, ProxyHls, ProxyState, StaleRefreshHook, UpstreamRequest,
    UpstreamResponse, UpstreamTransport,
};
use bakawatch_media::url_safety::guard::AllowList;
use bakawatch_media::url_safety::guard::{DnsLookup, DnsLookupError};
use bakawatch_store::media::seams::RoomExists;
use bakawatch_store::store::{LiveRooms, Tokens};
use bakawatch_store::tokens::{MintMeta, ProxyPayload};

#[derive(Clone, Default)]
struct FakeDns;

impl DnsLookup for FakeDns {
    fn lookup(&self, hostname: &str) -> Result<Vec<IpAddr>, DnsLookupError> {
        match hostname {
            "cdn.example" | "anchor.example" => Ok(vec!["93.184.216.34".parse().unwrap()]),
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

#[allow(clippy::unused_async_trait_impl)] // fake of an async trait for hermetic tests; nothing to await.
impl UpstreamTransport for FakeTransport {
    async fn fetch(
        &self,
        request: UpstreamRequest,
    ) -> Result<UpstreamResponse, bakawatch_media::proxy::UpstreamError> {
        self.seen.lock().expect("seen lock").push(request);
        self.script
            .lock()
            .expect("script lock")
            .pop_front()
            .expect("scripted upstream response")
            .map_err(bakawatch_media::proxy::UpstreamError::Fetch)
    }
}

#[derive(Clone, Default)]
struct NoopHook;

impl StaleRefreshHook for NoopHook {
    async fn on_stale_upstream(&self, _payload: &ProxyPayload) {}
}

#[derive(Clone)]
enum FakeHls {
    Passthrough,
    Rewrite { body: Vec<u8>, content_type: String },
}

#[allow(clippy::unused_async_trait_impl)] // fake of an async trait for hermetic tests; nothing to await.
impl HlsRewrite for FakeHls {
    async fn rewrite_playlist(
        &self,
        _body: Vec<u8>,
        _content_type: String,
        _target_url: String,
        _payload: ProxyPayload,
    ) -> HlsRewriteOutcome {
        match self {
            Self::Passthrough => HlsRewriteOutcome::Passthrough,
            Self::Rewrite { body, content_type } => HlsRewriteOutcome::Rewritten {
                body: body.clone(),
                content_type: content_type.clone(),
            },
        }
    }
}

type TestState = ProxyState<Tokens, FakeDns, FakeTransport, LiveRooms, NoopHook, FakeHls>;

struct Fixture {
    state: TestState,
    transport: FakeTransport,
}

async fn fixture(hls: FakeHls) -> Fixture {
    use bakawatch_schema::room::OwnerKind;
    use bakawatch_schema::room::create_room_state;

    let store = bakawatch_store::test_helpers::live_store().await;
    // Synthetic tokens carry `room_id: "room-1"`: seed it so the live room
    // check passes and the 200 paths stay covered.
    store
        .live
        .put_state(&create_room_state(
            "room-1",
            "owner-1",
            OwnerKind::User,
            1_700_000_000_000,
        ))
        .await
        .unwrap();
    let transport = FakeTransport::default();
    let state = ProxyState {
        tokens: store.tokens.clone(),
        dns: FakeDns,
        upstream: transport.clone(),
        rooms: store.live.clone(),
        stale_hook: NoopHook,
        hls,
        allow: AllowList::empty(),
    };
    Fixture { state, transport }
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

async fn fetch<S, D, T, R, K, H>(
    state: ProxyState<S, D, T, R, K, H>,
    token: &str,
    head: bool,
) -> (StatusCode, HeaderMap, Vec<u8>)
where
    S: bakawatch_store::tokens::TokenStore + Clone + Send + Sync + 'static,
    D: DnsLookup + Clone + Send + Sync + 'static,
    T: UpstreamTransport + Clone + Send + Sync + 'static,
    R: RoomExists + Clone + Send + Sync + 'static,
    K: StaleRefreshHook + Clone + Send + Sync + 'static,
    H: HlsRewrite + Clone + Send + Sync + 'static,
{
    let app = axum::Router::new().nest(
        "/api",
        bakawatch_media::proxy::routes::router(
            state,
            bakawatch_api::routes::proxy::proxy_error_response,
        ),
    );
    let mut req = Request::builder()
        .method(if head { "HEAD" } else { "GET" })
        .uri(format!("/api/media/proxy/{token}"))
        .body(Body::empty())
        .unwrap();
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

#[tokio::test]
async fn hls_body_flows_through_unchanged_until_t21() {
    let f = fixture(FakeHls::Passthrough).await;
    let token = mint(&f.state, MintMeta::default()).await;
    let playlist = b"#EXTM3U\n#EXT-X-VERSION:3\nseg.ts\n";
    f.transport.push(UpstreamResponse {
        status: 200,
        headers: vec![(
            "content-type".to_owned(),
            "application/vnd.apple.mpegurl".to_owned(),
        )],
        body: playlist.to_vec(),
    });
    let (status, _, body) = fetch(f.state, &token, false).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, playlist);
}

#[tokio::test]
async fn hls_rewrite_hook_result_is_served_when_t21_lands() {
    let f = fixture(FakeHls::Rewrite {
        body: b"#REWRITTEN\n".to_vec(),
        content_type: "application/vnd.apple.mpegurl; charset=utf-8".to_owned(),
    })
    .await;
    let token = mint(&f.state, MintMeta::default()).await;
    f.transport.push(UpstreamResponse {
        status: 200,
        headers: vec![(
            "content-type".to_owned(),
            "application/vnd.apple.mpegurl".to_owned(),
        )],
        body: b"#EXTM3U\n".to_vec(),
    });
    let (status, headers, body) = fetch(f.state, &token, false).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, b"#REWRITTEN\n");
    assert_eq!(
        headers["content-type"],
        "application/vnd.apple.mpegurl; charset=utf-8"
    );
}

#[tokio::test]
async fn synthetic_playlist_body_is_served_without_upstream_fetch() {
    let f = fixture(FakeHls::Passthrough).await;
    let token = mint_synthetic_playlist(
        &f.state.tokens,
        &f.state.dns,
        &f.state.allow,
        "#EXTM3U\n#PAIRED\n".to_owned(),
        "https://anchor.example/master.m3u8",
        MintMeta {
            room_id: Some("room-1".to_owned()),
            ..Default::default()
        },
        10_000_000,
    )
    .await
    .expect("synthetic mint");
    let (status, headers, body) = fetch(f.state.clone(), &token, false).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, b"#EXTM3U\n#PAIRED\n");
    assert_eq!(
        headers["content-type"],
        "application/vnd.apple.mpegurl; charset=utf-8"
    );
    assert_eq!(headers["access-control-allow-origin"], "*");
    assert_eq!(
        f.transport.seen(),
        [] as [bakawatch_media::proxy::UpstreamRequest; 0]
    );
    let (status, _, head_body) = fetch(f.state, &token, true).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(head_body, [] as [u8; 0]);
}

#[tokio::test]
async fn synthetic_body_with_raw_uri_is_refused_fail_closed() {
    let f = fixture(FakeHls::Passthrough).await;
    let token = mint_synthetic_playlist(
        &f.state.tokens,
        &f.state.dns,
        &f.state.allow,
        "#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"audio\",URI=\"https://cdn.example/a.m3u8\"\n"
            .to_owned(),
        "https://anchor.example/master.m3u8",
        MintMeta {
            room_id: Some("room-1".to_owned()),
            ..Default::default()
        },
        10_000_000,
    )
    .await
    .expect("synthetic mint");
    let (status, _, body) = fetch(f.state.clone(), &token, false).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    let problem: serde_json::Value = serde_json::from_slice(&body).expect("problem JSON");
    assert_eq!(problem["type"], "bakawatch:problem:proxy_body_invalid");
    assert_eq!(problem["error"], "proxy_body_invalid");
    assert_eq!(
        f.transport.seen(),
        [] as [bakawatch_media::proxy::UpstreamRequest; 0]
    );
    let (status, _, head_body) = fetch(f.state, &token, true).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(head_body, [] as [u8; 0]);
}

/// The real [`ProxyHls`] rewriter serves the rewritten master as MPEG-URL
/// through the public route (was `handler_serves_rewritten_playlist`).
#[tokio::test]
async fn route_serves_rewritten_playlist_as_mpegurl() {
    const MASTER: &str = "#EXTM3U\n\
        #EXT-X-VERSION:3\n\
        #EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=640x360\n\
        low.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=2000000,RESOLUTION=1280x720\n\
        https://cdn.example/hls/high.m3u8\n\
        #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"aud\",NAME=\"en\",DEFAULT=YES,URI=\"audio.m3u8\"\n\
        #EXT-X-SESSION-DATA:DATA-ID=\"com.example.title\",URI=\"sess.json\"\n";
    let store = bakawatch_store::test_helpers::live_store().await;
    let transport = FakeTransport::default();
    let state: ProxyState<
        Tokens,
        FakeDns,
        FakeTransport,
        LiveRooms,
        NoopHook,
        ProxyHls<Tokens, FakeDns>,
    > = ProxyState {
        tokens: store.tokens.clone(),
        dns: FakeDns,
        upstream: transport.clone(),
        rooms: store.live.clone(),
        stale_hook: NoopHook,
        hls: ProxyHls::new(store.tokens.clone(), FakeDns, AllowList::empty()),
        allow: AllowList::empty(),
    };
    let token = mint_or_reuse(
        &store.tokens,
        &FakeDns,
        &AllowList::empty(),
        "https://cdn.example/hls/master.m3u8",
        MintMeta::default(),
        10_000_000,
    )
    .await
    .expect("mint");
    transport.push(UpstreamResponse {
        status: 200,
        headers: vec![(
            "content-type".to_owned(),
            "application/vnd.apple.mpegurl".to_owned(),
        )],
        body: MASTER.as_bytes().to_vec(),
    });
    let (status, headers, body) = fetch(state, &token, false).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        headers["content-type"],
        "application/vnd.apple.mpegurl; charset=utf-8"
    );
    let text = std::str::from_utf8(&body).expect("utf8");
    assert!(text.contains("/api/media/proxy/"));
    assert!(!text.contains("cdn.example"));
    assert_eq!(transport.seen().len(), 1);
}
