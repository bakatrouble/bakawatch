//! Range-cap tests: a huge client `Range` is clamped to one
//! 256 KiB block and answered 206 with the capped `Content-Range`, so the
//! route never allocates for the whole ask. Blocks are pre-seeded, so no
//! provider channel is needed.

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
use std::time::Duration;

use axum::body::Body;
use axum::extract::ConnectInfo;
use http::{Method, Request, StatusCode};
use tower::ServiceExt as _;

use bakawatch_api::routes::local_range;
use bakawatch_media::local::serve::RangeService;
use bakawatch_media::local::{BLOCK_BYTES, MAX_SINGLE_READ_BYTES, viewer::issue_viewer_capability};
use bakawatch_realtime::hub::RoomHub;
use bakawatch_store::Store;
use bakawatch_store::media::LocalMediaMeta;

const SIZE: usize = 600_000;

#[allow(clippy::cast_possible_truncation, reason = "i % 251 < 251 fits u8.")]
fn data() -> Vec<u8> {
    (0..SIZE).map(|i| (i % 251) as u8).collect()
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "fixture consts (600_000, 256 KiB) fit u64/usize."
)]
async fn ready_state() -> (RangeService, Store, String, Vec<u8>) {
    let store = bakawatch_store::test_helpers::live_store().await;
    let data = data();
    store
        .media
        .meta_put(&LocalMediaMeta {
            id: "m1".to_owned(),
            room_id: "room-1".to_owned(),
            owner_user_id: "owner-1".to_owned(),
            name: "clip.mp4".to_owned(),
            size_bytes: Some(SIZE as u64),
            content_type: Some("video/mp4".to_owned()),
            ready: true,
            abr: None,
        })
        .await
        .unwrap();
    for (i, block) in data.chunks(BLOCK_BYTES as usize).enumerate() {
        store
            .media
            .block_put("m1", i as u64 * BLOCK_BYTES, block)
            .await
            .unwrap();
    }
    let hub = RoomHub::new(store.clone());
    let mut state =
        local_range::live_range_service(&hub, bakawatch_ratelimit::keys::ClientIpExtractor::new())
            .expect("live range service");
    state.provider_timeout = Duration::from_secs(5);
    state.providers.mark_ready("room-1", "m1", "owner-1", 7);
    let vt = issue_viewer_capability(&store, "room-1", "u1")
        .await
        .unwrap();
    (state, store, vt, data)
}

async fn get(state: RangeService, vt: &str, range: &str) -> (StatusCode, http::HeaderMap, Vec<u8>) {
    let uri = format!("/api/media/local/m1?vt={vt}&uid=u1");
    let mut req = Request::builder()
        .method(Method::GET)
        .uri(uri)
        .header("range", range)
        .body(Body::empty())
        .unwrap();
    req.extensions_mut().insert(ConnectInfo(SocketAddr::new(
        IpAddr::V4(Ipv4Addr::new(10, 0, 0, 7)),
        4433,
    )));
    let response = axum::Router::new()
        .nest("/api", local_range::router(state))
        .oneshot(req)
        .await
        .unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap()
        .to_vec();
    (status, headers, body)
}

#[tokio::test]
#[allow(
    clippy::cast_possible_truncation,
    reason = "256 KiB cap const fits usize."
)]
async fn huge_range_is_capped_to_one_block() {
    let max = MAX_SINGLE_READ_BYTES as usize;
    let size = SIZE as u64;

    let (state, _store, vt, data) = ready_state().await;
    let (status, headers, body) = get(state, &vt, "bytes=0-599999").await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(headers["content-range"], format!("bytes 0-262143/{size}"));
    assert_eq!(body.len(), max);
    assert_eq!(body, data[..max]);
}

#[tokio::test]
#[allow(
    clippy::cast_possible_truncation,
    reason = "256 KiB cap const fits usize."
)]
async fn open_ended_huge_range_is_capped_to_one_block() {
    let max = MAX_SINGLE_READ_BYTES as usize;
    let size = SIZE as u64;

    let (state, _store, vt, data) = ready_state().await;
    let (status, headers, body) = get(state, &vt, "bytes=100-").await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(headers["content-range"], format!("bytes 100-262243/{size}"));
    assert_eq!(body, data[100..100 + max]);
}
