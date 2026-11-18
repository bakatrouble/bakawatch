//! `serve_proxy` and mint tests with fakes: fake clock/store, fake DNS,
//! scripted upstream transport. No network, no sleeping.

use std::collections::VecDeque;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};

use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;

use super::handler::{ProxyState, RoomCheckError, RoomExists};
use super::hooks::{HlsRewrite, HlsRewriteOutcome, StaleRefreshHook};
use super::mint::mint_or_reuse;
use super::store::MemoryTokenStore;
use super::token::{MintMeta, ProxyPayload};
use super::transport::{UpstreamError, UpstreamRequest, UpstreamResponse, UpstreamTransport};
use crate::media::url_safety::AllowList;
use crate::media::url_safety::dns::{DnsLookup, DnsLookupError};

pub mod handler;
pub mod hls;
pub mod mint;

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
    async fn fetch(&self, request: UpstreamRequest) -> Result<UpstreamResponse, UpstreamError> {
        self.seen.lock().expect("seen lock").push(request);
        self.script
            .lock()
            .expect("script lock")
            .pop_front()
            .expect("scripted upstream response")
            .map_err(UpstreamError::Fetch)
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
    Rewrite { body: Vec<u8>, content_type: String },
}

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
            Self::Rewrite {
                body: rewritten,
                content_type,
            } => HlsRewriteOutcome::Rewritten {
                body: rewritten.clone(),
                content_type: content_type.clone(),
            },
        }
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

fn fixture(hls: FakeHls) -> Fixture {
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
        hls,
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

async fn read(response: Response) -> (StatusCode, HeaderMap, Vec<u8>) {
    let (parts, body) = response.into_parts();
    let bytes = axum::body::to_bytes(body, usize::MAX)
        .await
        .expect("body reads")
        .to_vec();
    (parts.status, parts.headers, bytes)
}
