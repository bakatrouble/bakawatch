//! ABR publish + HLS playlists (L03): validation, master/variant routes,
//! viewer gate, and the non-owner publish gate. Live store, fake provider,
//! no network.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented
)]
// Test-only crate: tests fail loudly on bugs instead of threading typed
// errors everywhere (see `Cargo.toml [lints]`).

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use axum::body::Body;
use axum::extract::ConnectInfo;
use http::{Method, Request, StatusCode};
use serde_json::{Value, json};
use tower::ServiceExt as _;

use bakawatch_api::routes::local_hls;
use bakawatch_api::routes::local_range;
use bakawatch_media::local::serve::RangeService;
use bakawatch_media::local::{
    apply_abr_to_meta, parse_abr_publish, viewer::issue_viewer_capability,
};
use bakawatch_realtime::hub::RoomHub;
use bakawatch_schema::room::create_room_state;
use bakawatch_schema::room::{OwnerKind, Role};
use bakawatch_schema::shared::AbrVariant;
use bakawatch_schema::ws::ClientMessage;
use bakawatch_store::Store;
use bakawatch_store::media::model::{AbrInfo, LocalMediaMeta};
use bakawatch_store::media::seams::MediaMetaStore as _;
use bakawatch_store::store::MediaCache;
use bakawatch_ws::{SocketState, WsState};

const ROOM: &str = "room-1";
const PARENT: &str = "parent-1";
const OWNER: &str = "owner-1";
const VIEWER: &str = "u1";
const VND_APPLE: &str = "application/vnd.apple.mpegurl";

fn variant(id: &str, height: u32, bandwidth: u64, size: u64) -> Value {
    json!({
        "localMediaId": id,
        "height": height,
        "bandwidth": bandwidth,
        "label": format!("{height}p"),
        "mimeType": "video/mp4",
        "sizeBytes": size,
        "name": format!("{id}.mp4"),
    })
}

fn publish_payload(parent: &str, duration: f64, variants: &[Value]) -> Value {
    json!({
        "type": "local-media:abr:publish",
        "roomId": ROOM,
        "parentLocalMediaId": parent,
        "durationSec": duration,
        "variants": variants,
    })
}

/// Decode the flat envelope into the media-owned view, then validate —
/// the same adaptation the WS transport performs.
fn decode_publish(
    payload: &Value,
) -> Result<bakawatch_media::local::AbrPublish, bakawatch_media::local::AbrPublishError> {
    let msg: bakawatch_schema::ws::AbrPublishMessage =
        serde_json::from_value(payload.clone()).expect("envelope shape");
    parse_abr_publish(bakawatch_media::local::AbrPublishFields {
        parent_local_media_id: &msg.parent_local_media_id,
        duration_sec: msg.duration_sec,
        variants: &msg.variants,
    })
}

fn abr_info() -> AbrInfo {
    AbrInfo {
        status: "ready".to_owned(),
        duration_sec: 120.0,
        variants: vec![
            AbrVariant {
                local_media_id: "v720".to_owned(),
                height: 720,
                bandwidth: 2_500_000,
                label: "720p".to_owned(),
                mime_type: Some("video/mp4".to_owned()),
                size_bytes: Some(30_000_000),
                name: "v720.mp4".to_owned(),
            },
            AbrVariant {
                local_media_id: "v480".to_owned(),
                height: 480,
                bandwidth: 1_200_000,
                label: "480p".to_owned(),
                mime_type: Some("video/mp4".to_owned()),
                size_bytes: Some(15_000_000),
                name: "v480.mp4".to_owned(),
            },
        ],
    }
}

async fn state() -> (RangeService<MediaCache>, Store) {
    let store = bakawatch_store::test_helpers::live_store().await;
    let ws = WsState::new(RoomHub::new(store.clone()));
    let range = local_range::live_range_service(&ws).expect("live range service");
    (range, store)
}

async fn seed_parent(store: &Store, abr: Option<AbrInfo>) -> String {
    let mut meta = LocalMediaMeta {
        id: PARENT.to_owned(),
        room_id: ROOM.to_owned(),
        owner_user_id: OWNER.to_owned(),
        name: "clip.mp4".to_owned(),
        size_bytes: Some(60_000_000),
        content_type: Some("video/mp4".to_owned()),
        ready: true,
        abr: None,
    };
    if let Some(abr) = abr {
        meta.abr = Some(abr);
    }
    store.media.meta_put(&meta).await.unwrap();
    store.media.owner_add(ROOM, OWNER, PARENT).await.unwrap();
    issue_viewer_capability(&store.media, ROOM, VIEWER)
        .await
        .unwrap()
}

fn ip(last: u8) -> IpAddr {
    IpAddr::V4(Ipv4Addr::new(10, 0, 0, last))
}

async fn get(app: axum::Router, uri: &str, from: IpAddr) -> (StatusCode, http::HeaderMap, Vec<u8>) {
    let mut req = Request::builder()
        .method(Method::GET)
        .uri(uri)
        .body(Body::empty())
        .unwrap();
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

fn uri(path: &str, vt: &str) -> String {
    format!("{path}?vt={vt}&uid={VIEWER}")
}

#[path = "local_hls/route_tests.rs"]
mod route_tests;
#[path = "local_hls/validation_tests.rs"]
mod validation_tests;
