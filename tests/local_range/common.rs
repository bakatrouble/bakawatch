//! Harness for the local-range tests: the deterministic fixture bytes, the
//! live range service, the ready-media seeder, the fake provider, and the
//! oneshot request helper.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::body::Body;
use axum::extract::ConnectInfo;
use http::{HeaderMap, Method, Request, StatusCode};
use tower::ServiceExt as _;

use bakawatch_api::routes::local_range;
use bakawatch_media::local::serve::RangeService;
use bakawatch_media::local::{relay::ProviderTable, viewer::issue_viewer_capability};
use bakawatch_ratelimit::keys::ClientIpExtractor;
use bakawatch_realtime::hub::RoomHub;
use bakawatch_store::Store;
use bakawatch_store::media::LocalMediaMeta;

pub(crate) const ROOM: &str = "room-1";
pub(crate) const MEDIA: &str = "m1";
pub(crate) const OWNER: &str = "owner-1";
pub(crate) const VIEWER: &str = "u1";
pub(crate) const SIZE: usize = 600_000;

/// Deterministic fixture bytes: `i % 251`.
#[allow(clippy::cast_possible_truncation, reason = "i % 251 < 251 fits u8.")]
pub(crate) fn fixture() -> Vec<u8> {
    (0..SIZE).map(|i| (i % 251) as u8).collect()
}

pub(crate) async fn test_state(timeout: Duration) -> (RangeService, Store) {
    let store = bakawatch_store::test_helpers::live_store().await;
    let hub = RoomHub::new(store.clone());
    let mut state = local_range::live_range_service(&hub, ClientIpExtractor::new())
        .expect("live range service");
    state.provider_timeout = timeout;
    (state, store)
}

pub(crate) async fn seed_ready(store: &Store, providers: &ProviderTable, socket: u64) -> String {
    store
        .media
        .meta_put(&LocalMediaMeta {
            id: MEDIA.to_owned(),
            room_id: ROOM.to_owned(),
            owner_user_id: OWNER.to_owned(),
            name: "clip.mp4".to_owned(),
            size_bytes: Some(SIZE as u64),
            content_type: Some("video/mp4".to_owned()),
            ready: true,
            abr: None,
        })
        .await
        .unwrap();
    store.media.owner_add(ROOM, OWNER, MEDIA).await.unwrap();
    providers.mark_ready(ROOM, MEDIA, OWNER, socket);
    issue_viewer_capability(store, ROOM, VIEWER).await.unwrap()
}

/// Fake provider: answers every `local-media:read` from `data`, counting
/// reads. Returns the counter and a subscribed-ready signal the caller must
/// wait on before sending requests (fan-out drops without receivers).
#[allow(
    clippy::cast_possible_truncation,
    reason = "read offsets in tests are block-scale; fit usize."
)]
pub(crate) fn spawn_provider(
    state: &RangeService,
    data: Vec<u8>,
) -> (Arc<AtomicUsize>, tokio::sync::oneshot::Receiver<()>) {
    let mut rx = state.events.subscribe();
    let pending = state.pending.clone();
    let reads = Arc::new(AtomicUsize::new(0));
    let (ready_tx, ready_rx) = tokio::sync::oneshot::channel::<()>();
    let counter = reads.clone();
    tokio::spawn(async move {
        let _ = ready_tx.send(());
        while let Ok(event) = rx.recv().await {
            if event.value["type"].as_str() != Some("local-media:read") {
                continue;
            }
            let request_id = event.value["requestId"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            let start = event.value["start"].as_u64().unwrap_or(0) as usize;
            let end = event.value["end"].as_u64().unwrap_or(0) as usize;
            counter.fetch_add(1, Ordering::SeqCst);
            let end = end.min(data.len().saturating_sub(1));
            let bytes = if start <= end {
                data[start..=end].to_vec()
            } else {
                Vec::new()
            };
            pending.complete(&request_id, Ok(bytes));
        }
    });
    (reads, ready_rx)
}

pub(crate) fn ip(last: u8) -> IpAddr {
    IpAddr::V4(Ipv4Addr::new(10, 0, 0, last))
}

pub(crate) async fn request(
    app: axum::Router,
    method: Method,
    uri: &str,
    from: IpAddr,
    range: Option<&str>,
) -> (StatusCode, HeaderMap, Vec<u8>) {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(range) = range {
        builder = builder.header("range", range);
    }
    let mut req = builder.body(Body::empty()).unwrap();
    req.extensions_mut()
        .insert(ConnectInfo(SocketAddr::new(from, 4433)));
    let response = app.oneshot(req).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap()
        .to_vec();
    (status, headers, body)
}

pub(crate) fn get_uri(vt: Option<&str>) -> String {
    match vt {
        Some(vt) => format!("/api/media/local/{MEDIA}?vt={vt}&uid={VIEWER}"),
        None => format!("/api/media/local/{MEDIA}?uid={VIEWER}"),
    }
}
