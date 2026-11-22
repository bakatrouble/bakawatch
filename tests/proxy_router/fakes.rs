//! Fakes and call plumbing for the `proxy_router` scenarios: DNS,
//! upstream transport, room checks, the stale hook, and HLS rewriting.

use std::collections::VecDeque;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, Request, StatusCode};
use tower::ServiceExt;

use bakasync_media::proxy::{
    HlsRewrite, HlsRewriteOutcome, MintMeta, ProxyPayload, ProxyState, RoomCheckError, RoomExists,
    StaleRefreshHook, UpstreamRequest, UpstreamResponse, UpstreamTransport, mint_or_reuse,
};
use bakasync_media::url_safety::AllowList;
use bakasync_media::url_safety::dns::{DnsLookup, DnsLookupError};

use bakasync_store::test_helpers::{LiveValkey, live_valkey};
use bakasync_store::valkey::Store;

#[derive(Clone, Default)]
pub(crate) struct FakeDns;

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
pub(crate) struct FakeTransport {
    script: Arc<Mutex<VecDeque<Result<UpstreamResponse, String>>>>,
    seen: Arc<Mutex<Vec<UpstreamRequest>>>,
}

impl FakeTransport {
    pub(crate) fn push(&self, response: UpstreamResponse) {
        self.script
            .lock()
            .expect("script lock")
            .push_back(Ok(response));
    }

    pub(crate) fn seen(&self) -> Vec<UpstreamRequest> {
        self.seen.lock().expect("seen lock").clone()
    }
}

#[allow(clippy::unused_async_trait_impl)] // fake of an async trait for hermetic tests; nothing to await.
impl UpstreamTransport for FakeTransport {
    async fn fetch(
        &self,
        request: UpstreamRequest,
    ) -> Result<UpstreamResponse, bakasync_media::proxy::UpstreamError> {
        self.seen.lock().expect("seen lock").push(request);
        self.script
            .lock()
            .expect("script lock")
            .pop_front()
            .expect("scripted upstream response")
            .map_err(bakasync_media::proxy::UpstreamError::Fetch)
    }
}

#[derive(Clone)]
pub(crate) struct FakeRooms {
    pub(crate) exists: bool,
    pub(crate) fail: bool,
}

#[allow(clippy::unused_async_trait_impl)] // fake of an async trait for hermetic tests; nothing to await.
impl RoomExists for FakeRooms {
    async fn room_exists(&self, _room_id: &str) -> Result<bool, RoomCheckError> {
        if self.fail {
            return Err(RoomCheckError::Store("down".to_owned()));
        }
        Ok(self.exists)
    }
}

#[derive(Clone, Default)]
pub(crate) struct RecordingStaleHook {
    pub(crate) calls: Arc<Mutex<Vec<ProxyPayload>>>,
}

impl StaleRefreshHook for RecordingStaleHook {
    async fn on_stale_upstream(&self, payload: &ProxyPayload) {
        self.calls.lock().expect("calls lock").push(payload.clone());
    }
}

#[derive(Clone)]
pub(crate) enum FakeHls {
    Passthrough,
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
        HlsRewriteOutcome::Passthrough
    }
}

pub(crate) type TestState =
    ProxyState<Store, FakeDns, FakeTransport, FakeRooms, RecordingStaleHook, FakeHls>;

pub(crate) struct Fixture {
    /// Holds the database lock for the whole test.
    pub(crate) valkey: LiveValkey,
    pub(crate) state: TestState,
    pub(crate) transport: FakeTransport,
    pub(crate) stale: RecordingStaleHook,
}

pub(crate) async fn fixture() -> Fixture {
    let valkey = live_valkey().await;
    let store = valkey.store.clone();
    let transport = FakeTransport::default();
    let recorder = RecordingStaleHook::default();
    let state = ProxyState {
        tokens: store.clone(),
        dns: FakeDns,
        upstream: transport.clone(),
        rooms: FakeRooms {
            exists: true,
            fail: false,
        },
        stale_hook: recorder.clone(),
        hls: FakeHls::Passthrough,
        allow: AllowList::empty(),
    };
    Fixture {
        valkey,
        state,
        transport,
        stale: recorder,
    }
}

pub(crate) fn ok(body: &[u8]) -> UpstreamResponse {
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

pub(crate) async fn mint(state: &TestState, meta: MintMeta) -> String {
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

pub(crate) async fn fetch(
    state: TestState,
    token: &str,
    head: bool,
    range: Option<&str>,
) -> (StatusCode, HeaderMap, Vec<u8>) {
    let app = axum::Router::new().nest(
        "/api",
        bakasync_media::proxy::routes::router(
            state,
            bakasync_api::routes::proxy::proxy_error_response,
        ),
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
pub(crate) fn assert_problem(body: &[u8], code: &str, error: &str) {
    let value: serde_json::Value = serde_json::from_slice(body).expect("problem JSON");
    assert_eq!(value["type"], format!("bakasync:problem:{code}"));
    assert_eq!(value["error"], error);
}
