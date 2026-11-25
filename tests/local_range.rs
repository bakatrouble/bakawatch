//! Local-file relay integration tests (L01): range route end to end with the
//! live store and a fake provider channel (no network).
//!
//! The fake provider subscribes to the in-process fan-out, answers
//! `local-media:read` events by completing the parked request, and counts
//! reads — so a second identical GET must not cause a second provider read.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented,
    reason = "test code: panics and dbg output are the failure report"
)]
// Test-only crate: tests fail loudly on bugs instead of threading typed
// errors everywhere (see `Cargo.toml [lints]`).

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::body::Body;
use axum::extract::ConnectInfo;
use http::{HeaderMap, Method, Request, StatusCode};
use tower::ServiceExt as _;

use bakawatch_api::routes::local_gate::LocalViewerExtractor;
use bakawatch_api::routes::local_range;
use bakawatch_media::local::serve::RangeService;
use bakawatch_media::local::{relay::ProviderTable, viewer::issue_viewer_capability};
use bakawatch_realtime::hub::RoomHub;
use bakawatch_store::Store;
use bakawatch_store::media::LocalMediaMeta;

const ROOM: &str = "room-1";
const MEDIA: &str = "m1";
const OWNER: &str = "owner-1";
const VIEWER: &str = "u1";
const SIZE: usize = 600_000;

/// Deterministic fixture bytes: `i % 251`.
#[allow(clippy::cast_possible_truncation, reason = "i % 251 < 251 fits u8.")]
fn fixture() -> Vec<u8> {
    (0..SIZE).map(|i| (i % 251) as u8).collect()
}

async fn test_state(timeout: Duration) -> (RangeService, Store) {
    let store = bakawatch_store::test_helpers::live_store().await;
    let hub = RoomHub::new(store.clone());
    let mut state = local_range::live_range_service(&hub).expect("live range service");
    state.provider_timeout = timeout;
    (state, store)
}

async fn seed_ready(store: &Store, providers: &ProviderTable, socket: u64) -> String {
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
fn spawn_provider(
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

fn ip(last: u8) -> IpAddr {
    IpAddr::V4(Ipv4Addr::new(10, 0, 0, last))
}

async fn request(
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

fn get_uri(vt: Option<&str>) -> String {
    match vt {
        Some(vt) => format!("/api/media/local/{MEDIA}?vt={vt}&uid={VIEWER}"),
        None => format!("/api/media/local/{MEDIA}?uid={VIEWER}"),
    }
}

#[tokio::test]
async fn vt_validation_and_ip_bind() {
    let (state, store) = test_state(Duration::from_secs(5)).await;
    let vt = seed_ready(&store, &state.providers, 7).await;
    let data = fixture();
    let (_reads, ready) = spawn_provider(&state, data);
    ready.await.unwrap();

    // Missing vt fails.
    let app = axum::Router::new().nest("/api", local_range::router(state.clone()));
    let (status, _, _) = request(app, Method::GET, &get_uri(None), ip(7), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Wrong vt fails.
    let app = axum::Router::new().nest("/api", local_range::router(state.clone()));
    let (status, _, _) = request(app, Method::GET, &get_uri(Some("wrong")), ip(7), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Correct vt binds to the first IP and serves.
    let app = axum::Router::new().nest("/api", local_range::router(state.clone()));
    let (status, _, body) = request(app, Method::GET, &get_uri(Some(&vt)), ip(7), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body.len(), SIZE);

    // Another IP with the same vt fails.
    let app = axum::Router::new().nest("/api", local_range::router(state.clone()));
    let (status, _, _) = request(app, Method::GET, &get_uri(Some(&vt)), ip(9), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn owner_offline_is_410_and_the_capability_survives_the_return() {
    let (state, store) = test_state(Duration::from_secs(5)).await;
    let vt = seed_ready(&store, &state.providers, 7).await;
    let data = fixture();
    let (_reads, ready) = spawn_provider(&state, data);
    ready.await.unwrap();

    let app = axum::Router::new().nest("/api", local_range::router(state.clone()));
    let (status, _, _) = request(app, Method::GET, &get_uri(Some(&vt)), ip(7), None).await;
    assert_eq!(status, StatusCode::OK);

    // Provider leaves: the viewer gets the owner-offline answer, not 403, and
    // the capability is kept.
    assert!(state.providers.mark_unready(ROOM, MEDIA, 7));
    let app = axum::Router::new().nest("/api", local_range::router(state.clone()));
    let (status, _, body) = request(app, Method::GET, &get_uri(Some(&vt)), ip(7), None).await;
    assert_eq!(status, StatusCode::GONE);
    assert!(String::from_utf8_lossy(&body).contains("owner_offline"));
    assert!(
        store
            .media
            .viewer_get(ROOM, VIEWER)
            .await
            .unwrap()
            .is_some()
    );

    // Owner back: the same vt serves again without a remint.
    state.providers.mark_ready(ROOM, MEDIA, OWNER, 7);
    let app = axum::Router::new().nest("/api", local_range::router(state.clone()));
    let (status, _, body) = request(app, Method::GET, &get_uri(Some(&vt)), ip(7), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body.len(), SIZE);
}

#[tokio::test]
async fn range_rules_cover_full_valid_invalid_and_out_of_range() {
    let (state, store) = test_state(Duration::from_secs(5)).await;
    let vt = seed_ready(&store, &state.providers, 7).await;
    let data = fixture();
    let (_reads, ready) = spawn_provider(&state, data.clone());
    ready.await.unwrap();
    let size = SIZE as u64;

    // No range: 200 with the whole object and private max-age=15.
    let app = axum::Router::new().nest("/api", local_range::router(state.clone()));
    let (status, headers, body) = request(app, Method::GET, &get_uri(Some(&vt)), ip(7), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, data);
    assert!(headers.get("content-range").is_none());
    assert_eq!(headers["cache-control"], "private, max-age=15");
    assert_eq!(headers["accept-ranges"], "bytes");
    assert_eq!(headers["content-type"], "video/mp4");

    // Valid range: 206 with content-range.
    let app = axum::Router::new().nest("/api", local_range::router(state.clone()));
    let (status, headers, body) = request(
        app,
        Method::GET,
        &get_uri(Some(&vt)),
        ip(7),
        Some("bytes=0-99"),
    )
    .await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(headers["content-range"], format!("bytes 0-99/{size}"));
    assert_eq!(body, data[..100]);

    // Open-ended and suffix ranges.
    let app = axum::Router::new().nest("/api", local_range::router(state.clone()));
    let (status, _, body) = request(
        app,
        Method::GET,
        &get_uri(Some(&vt)),
        ip(7),
        Some("bytes=599990-"),
    )
    .await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(body, data[599_990..]);

    let app = axum::Router::new().nest("/api", local_range::router(state.clone()));
    let (status, headers, body) = request(
        app,
        Method::GET,
        &get_uri(Some(&vt)),
        ip(7),
        Some("bytes=-50"),
    )
    .await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(
        headers["content-range"],
        format!("bytes 599950-599999/{size}")
    );
    assert_eq!(body, data[SIZE - 50..]);

    // Invalid range header is ignored: 200 full.
    let app = axum::Router::new().nest("/api", local_range::router(state.clone()));
    let (status, _, body) = request(
        app,
        Method::GET,
        &get_uri(Some(&vt)),
        ip(7),
        Some("bytes=abc"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, data);

    // Out of range: 416 with the */size form.
    let app = axum::Router::new().nest("/api", local_range::router(state.clone()));
    let (status, headers, _) = request(
        app,
        Method::GET,
        &get_uri(Some(&vt)),
        ip(7),
        Some("bytes=600000-"),
    )
    .await;
    assert_eq!(status, StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(headers["content-range"], format!("bytes */{size}"));
}

#[tokio::test]
async fn block_cache_hit_avoids_a_provider_read() {
    let (state, store) = test_state(Duration::from_secs(5)).await;
    let vt = seed_ready(&store, &state.providers, 7).await;
    let data = fixture();
    let (provider_calls, ready) = spawn_provider(&state, data);
    ready.await.unwrap();

    for _ in 0..2 {
        let app = axum::Router::new().nest("/api", local_range::router(state.clone()));
        let (status, _, body) = request(
            app,
            Method::GET,
            &get_uri(Some(&vt)),
            ip(7),
            Some("bytes=0-99"),
        )
        .await;
        assert_eq!(status, StatusCode::PARTIAL_CONTENT);
        assert_eq!(body.len(), 100);
    }
    assert_eq!(
        provider_calls.load(Ordering::SeqCst),
        1,
        "second GET must hit the block cache"
    );
    assert_eq!(state.pending.pending_count(), 0, "no request may leak");
}

#[tokio::test]
async fn provider_timeout_gives_504() {
    let (state, store) = test_state(Duration::from_millis(100)).await;
    let vt = seed_ready(&store, &state.providers, 7).await;
    // No provider task: nobody answers the parked read.
    let app = axum::Router::new().nest("/api", local_range::router(state.clone()));
    let (status, _, body) = request(app, Method::GET, &get_uri(Some(&vt)), ip(7), None).await;
    assert_eq!(status, StatusCode::GATEWAY_TIMEOUT);
    assert!(String::from_utf8_lossy(&body).contains("provider_timeout"));
    assert_eq!(
        state.pending.pending_count(),
        0,
        "timed-out request is dropped"
    );
}

#[tokio::test]
async fn head_returns_headers_without_body() {
    let (state, store) = test_state(Duration::from_secs(5)).await;
    let vt = seed_ready(&store, &state.providers, 7).await;
    let data = fixture();
    let (_reads, ready) = spawn_provider(&state, data);
    ready.await.unwrap();

    let app = axum::Router::new().nest("/api", local_range::router(state.clone()));
    let (status, headers, body) = request(
        app,
        Method::HEAD,
        &get_uri(Some(&vt)),
        ip(7),
        Some("bytes=0-99"),
    )
    .await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(headers["content-length"], "100");
    assert_eq!(
        headers["content-range"],
        format!("bytes 0-99/{}", SIZE as u64)
    );
    assert_eq!(body, [] as [u8; 0]);

    let app = axum::Router::new().nest("/api", local_range::router(state.clone()));
    let (status, headers, body) =
        request(app, Method::HEAD, &get_uri(Some(&vt)), ip(7), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["content-length"], SIZE.to_string());
    assert_eq!(body, [] as [u8; 0]);
}

#[test]
fn viewer_extractor_keys_on_uid() {
    use tower_governor::key_extractor::KeyExtractor as _;
    let req = http::Request::builder()
        .uri("/api/media/local/m1?vt=abc&uid=u-1")
        .body(())
        .unwrap();
    assert_eq!(
        LocalViewerExtractor.extract(&req).unwrap(),
        "u-1".to_owned()
    );
    let missing = http::Request::builder()
        .uri("/api/media/local/m1?vt=abc")
        .body(())
        .unwrap();
    assert!(LocalViewerExtractor.extract(&missing).is_err());
}
