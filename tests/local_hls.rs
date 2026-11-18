//! ABR publish + HLS playlists (L03): validation, master/variant routes,
//! viewer gate, and the non-owner publish gate. Fake store, fake provider,
//! no network. The live-Valkey test is ignored like the other suites.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use axum::body::Body;
use axum::extract::ConnectInfo;
use http::{Method, Request, StatusCode};
use serde_json::{Value, json};
use tower::ServiceExt as _;

use bakasync::media::local::{
    AbrInfo, AbrVariant, LocalMediaMeta, MediaMetaStore as _, MemoryLocalStore, apply_abr_to_meta,
    parse_abr_publish, relay::ProviderTable, viewer::issue_viewer_capability,
};
use bakasync::realtime::{OwnerKind, Role, create_room_state};
use bakasync::routes::local_hls;
use bakasync::routes::local_range::LocalRangeState;
use bakasync::ws::{Fanout, InboundEnvelope, RoomBackend, SocketState, WsState};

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

fn publish_payload(parent: &str, duration: f64, variants: Vec<Value>) -> Value {
    json!({
        "type": "local-media:abr:publish",
        "roomId": ROOM,
        "parentLocalMediaId": parent,
        "durationSec": duration,
        "variants": variants,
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

fn state() -> (LocalRangeState<MemoryLocalStore>, MemoryLocalStore) {
    let store = MemoryLocalStore::with_clock(1_000_000);
    let state = LocalRangeState {
        store: store.clone(),
        fanout: Fanout::new(64),
        pending: Default::default(),
        providers: ProviderTable::default(),
        provider_timeout: std::time::Duration::from_secs(5),
    };
    (state, store)
}

async fn seed_parent(store: &MemoryLocalStore, abr: Option<AbrInfo>) -> String {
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
    store.meta_put(&meta).await.unwrap();
    store.owner_add(ROOM, OWNER, PARENT).await.unwrap();
    issue_viewer_capability(store, ROOM, VIEWER).await.unwrap()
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

// --- validation ---

#[test]
fn publish_rejects_bad_count() {
    let no_variants = publish_payload(PARENT, 120.0, vec![]);
    assert_eq!(
        parse_abr_publish(&no_variants).unwrap_err().0,
        "bad_variant_count"
    );
    let nine: Vec<Value> = (0..9)
        .map(|i| variant(&format!("v{i}"), 100 + i as u32, 1_000_000, 1_000_000))
        .collect();
    assert_eq!(
        parse_abr_publish(&publish_payload(PARENT, 120.0, nine))
            .unwrap_err()
            .0,
        "bad_variant_count"
    );
}

#[test]
fn publish_rejects_duplicates() {
    let dup_height = publish_payload(
        PARENT,
        120.0,
        vec![
            variant("a", 720, 1_000_000, 5_000_000),
            variant("b", 720, 2_000_000, 6_000_000),
        ],
    );
    assert_eq!(
        parse_abr_publish(&dup_height).unwrap_err().0,
        "duplicate_height"
    );
    let dup_id = publish_payload(
        PARENT,
        120.0,
        vec![
            variant("a", 720, 1_000_000, 5_000_000),
            variant("a", 480, 2_000_000, 6_000_000),
        ],
    );
    assert_eq!(
        parse_abr_publish(&dup_id).unwrap_err().0,
        "duplicate_variant_id"
    );
}

#[test]
fn publish_rejects_bad_bounds() {
    let base = || variant("a", 720, 1_000_000, 5_000_000);
    let mut over_bw = base();
    over_bw["bandwidth"] = json!(200_000_001u64);
    assert_eq!(
        parse_abr_publish(&publish_payload(PARENT, 120.0, vec![over_bw]))
            .unwrap_err()
            .0,
        "bad_bandwidth"
    );
    let mut zero_size = base();
    zero_size["sizeBytes"] = json!(0u64);
    assert_eq!(
        parse_abr_publish(&publish_payload(PARENT, 120.0, vec![zero_size]))
            .unwrap_err()
            .0,
        "bad_size"
    );
    let mut long_label = base();
    long_label["label"] = json!("x".repeat(65));
    assert_eq!(
        parse_abr_publish(&publish_payload(PARENT, 120.0, vec![long_label]))
            .unwrap_err()
            .0,
        "bad_label"
    );
    let mut bad_height = base();
    bad_height["height"] = json!(0u64);
    assert_eq!(
        parse_abr_publish(&publish_payload(PARENT, 120.0, vec![bad_height]))
            .unwrap_err()
            .0,
        "bad_height"
    );
    assert_eq!(
        parse_abr_publish(&publish_payload(PARENT, 0.0, vec![base()]))
            .unwrap_err()
            .0,
        "bad_duration"
    );
    let mut no_parent = publish_payload(PARENT, 120.0, vec![base()]);
    no_parent
        .as_object_mut()
        .unwrap()
        .remove("parentLocalMediaId");
    assert_eq!(parse_abr_publish(&no_parent).unwrap_err().0, "bad_parent");
}

#[test]
fn publish_accepts_valid_and_applies_to_meta() {
    let payload = publish_payload(PARENT, 120.0, vec![variant("a", 720, 1_000_000, 5_000_000)]);
    let publish = parse_abr_publish(&payload).unwrap();
    assert_eq!(publish.parent_id, PARENT);
    assert_eq!(publish.variants.len(), 1);
    let mut meta = LocalMediaMeta {
        id: PARENT.to_owned(),
        room_id: ROOM.to_owned(),
        owner_user_id: OWNER.to_owned(),
        name: String::new(),
        size_bytes: None,
        content_type: None,
        ready: true,
        abr: None,
    };
    apply_abr_to_meta(&mut meta, &publish);
    let abr = meta.abr.unwrap();
    assert_eq!(abr.status, "ready");
    assert_eq!(abr.duration_sec, 120.0);
    assert_eq!(abr.variants.len(), 1);
}

// --- master route ---

#[tokio::test]
async fn master_lists_variants_with_bandwidth_resolution_uri() {
    let (state, store) = state();
    let vt = seed_parent(&store, Some(abr_info())).await;
    state.providers.mark_ready(ROOM, PARENT, OWNER, 7);
    let app = local_hls::router(state);
    let (status, headers, body) = get(app, &uri("/api/media/local/parent-1/hls", &vt), ip(7)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["content-type"], VND_APPLE);
    assert_eq!(headers["cache-control"], "private, max-age=5");
    let text = String::from_utf8(body).unwrap();
    let playlist = m3u8_rs::parse_playlist_res(text.as_bytes()).unwrap();
    let m3u8_rs::Playlist::MasterPlaylist(master) = playlist else {
        panic!("expected a master playlist");
    };
    assert_eq!(master.variants.len(), 2);
    assert_eq!(master.variants[0].bandwidth, 2_500_000);
    let res = master.variants[0].resolution.unwrap();
    assert_eq!((res.width, res.height), (1280, 720));
    // CODECS unknown for plain video/mp4: omitted, never invented.
    assert!(master.variants[0].codecs.is_none());
    assert!(
        master.variants[0]
            .uri
            .contains("/api/media/local/parent-1/hls/v720")
    );
    assert!(master.variants[0].uri.contains(&format!("vt={vt}")));
}

#[tokio::test]
async fn master_falls_back_to_single_variant_without_abr() {
    let (state, store) = state();
    let vt = seed_parent(&store, None).await;
    state.providers.mark_ready(ROOM, PARENT, OWNER, 7);
    let app = local_hls::router(state);
    let (status, _, body) = get(app, &uri("/api/media/local/parent-1/hls", &vt), ip(7)).await;
    assert_eq!(status, StatusCode::OK);
    let text = String::from_utf8(body).unwrap();
    let m3u8_rs::Playlist::MasterPlaylist(master) =
        m3u8_rs::parse_playlist_res(text.as_bytes()).unwrap()
    else {
        panic!("expected a master playlist");
    };
    assert_eq!(master.variants.len(), 1);
    assert!(
        master.variants[0]
            .uri
            .contains("/api/media/local/parent-1/hls/parent-1")
    );
    assert!(master.variants[0].resolution.is_none());
}

// --- variant route ---

#[tokio::test]
async fn variant_playlist_is_valid_m3u8_with_byte_ranges() {
    let (state, store) = state();
    let vt = seed_parent(&store, Some(abr_info())).await;
    state.providers.mark_ready(ROOM, PARENT, OWNER, 7);
    let app = local_hls::router(state);
    let (status, headers, body) =
        get(app, &uri("/api/media/local/parent-1/hls/v720", &vt), ip(7)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["content-type"], VND_APPLE);
    let text = String::from_utf8(body).unwrap();
    let m3u8_rs::Playlist::MediaPlaylist(media) =
        m3u8_rs::parse_playlist_res(text.as_bytes()).unwrap()
    else {
        panic!("expected a media playlist");
    };
    assert!(media.end_list);
    assert_eq!(media.target_duration, 6);
    // 120 s at 6 s per segment: 20 segments covering 30 MB exactly.
    assert_eq!(media.segments.len(), 20);
    let first = &media.segments[0];
    assert_eq!(first.duration, 6.0);
    let range = first.byte_range.as_ref().unwrap();
    assert_eq!((range.offset, range.length), (Some(0), 1_500_000));
    let last = media.segments.last().unwrap();
    let last_end = last.byte_range.as_ref().unwrap().offset.unwrap()
        + last.byte_range.as_ref().unwrap().length;
    assert_eq!(last_end, 30_000_000);
    assert!(
        media
            .segments
            .iter()
            .all(|s| s.uri.contains("/api/media/local/v720?"))
    );
    assert!(text.contains("#EXT-X-ENDLIST"));
}

#[tokio::test]
async fn variant_unknown_id_is_404_and_bad_vt_is_403() {
    let (state, store) = state();
    let vt = seed_parent(&store, Some(abr_info())).await;
    state.providers.mark_ready(ROOM, PARENT, OWNER, 7);
    let app = local_hls::router(state.clone());
    let (status, _, _) = get(app, &uri("/api/media/local/parent-1/hls/nope", &vt), ip(7)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let app = local_hls::router(state);
    let (status, _, _) = get(
        app,
        &uri("/api/media/local/parent-1/hls/v720", "wrong"),
        ip(7),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn hls_routes_answer_410_when_provider_offline() {
    let (state, store) = state();
    let vt = seed_parent(&store, Some(abr_info())).await;
    state.providers.mark_ready(ROOM, PARENT, OWNER, 7);
    assert!(state.providers.mark_unready(ROOM, PARENT, 7));
    let app = local_hls::router(state.clone());
    let (status, _, _) = get(app, &uri("/api/media/local/parent-1/hls", &vt), ip(7)).await;
    assert_eq!(status, StatusCode::GONE);
    // The 410 invalidated the room's viewers, so mint a fresh capability.
    let vt = issue_viewer_capability(&store, ROOM, VIEWER).await.unwrap();
    let app = local_hls::router(state);
    let (status, _, _) = get(app, &uri("/api/media/local/parent-1/hls/v720", &vt), ip(7)).await;
    assert_eq!(status, StatusCode::GONE);
}

// --- inbound publish gate ---

fn envelope(value: Value) -> InboundEnvelope {
    serde_json::from_value(value).unwrap()
}

async fn recv_text(rx: &mut tokio::sync::mpsc::Receiver<axum::extract::ws::Message>) -> Value {
    use axum::extract::ws::Message;
    match rx.recv().await.unwrap() {
        Message::Text(text) => serde_json::from_str(&text).unwrap(),
        other => panic!("expected text, got {other:?}"),
    }
}

#[tokio::test]
async fn guest_publish_gets_unauthorized() {
    let state = WsState::new();
    let (tx, mut rx) = tokio::sync::mpsc::channel(8);
    let mut sock = SocketState::new(1);
    let ok = bakasync::ws::dispatch_inbound_envelope(
        &state,
        &tx,
        &mut sock,
        &None,
        envelope(publish_payload(
            PARENT,
            120.0,
            vec![variant("a", 720, 1_000_000, 5_000_000)],
        )),
    )
    .await;
    assert!(ok);
    let event = recv_text(&mut rx).await;
    assert_eq!(event["type"], "room:error");
    assert_eq!(event["payload"]["code"], "unauthorized");
}

#[tokio::test]
async fn moderator_non_owner_publish_gets_unauthorized() {
    let state = WsState::new();
    if let RoomBackend::Fake(fake) = state.backend() {
        fake.lock().await.rooms.insert(
            ROOM.to_owned(),
            create_room_state(ROOM, OWNER, OwnerKind::User, 1_700_000_000_000),
        );
    } else {
        panic!("expected the fake backend");
    }
    // Provider presence names the file owner, not this moderator.
    state.providers().mark_ready(ROOM, PARENT, OWNER, 9);
    let (tx, mut rx) = tokio::sync::mpsc::channel(8);
    let mut sock = SocketState::new(2);
    sock.rooms.insert(ROOM.to_owned());
    sock.user_id = Some("mod-1".to_owned());
    sock.role = Role::Moderator;
    let ok = bakasync::ws::dispatch_inbound_envelope(
        &state,
        &tx,
        &mut sock,
        &None,
        envelope(publish_payload(
            PARENT,
            120.0,
            vec![variant("a", 720, 1_000_000, 5_000_000)],
        )),
    )
    .await;
    assert!(ok);
    let event = recv_text(&mut rx).await;
    assert_eq!(event["type"], "room:error");
    assert_eq!(event["payload"]["code"], "unauthorized");
}

#[tokio::test]
async fn owner_publish_bumps_revision_fans_snapshot_and_replies_ready() {
    let state = WsState::new();
    if let RoomBackend::Fake(fake) = state.backend() {
        fake.lock().await.rooms.insert(
            ROOM.to_owned(),
            create_room_state(ROOM, OWNER, OwnerKind::User, 1_700_000_000_000),
        );
    } else {
        panic!("expected the fake backend");
    }
    state.providers().mark_ready(ROOM, PARENT, OWNER, 7);
    let mut fanout = state.subscribe();
    let (tx, mut rx) = tokio::sync::mpsc::channel(8);
    let mut sock = SocketState::new(7);
    sock.rooms.insert(ROOM.to_owned());
    sock.user_id = Some(OWNER.to_owned());
    sock.role = Role::Owner;
    let ok = bakasync::ws::dispatch_inbound_envelope(
        &state,
        &tx,
        &mut sock,
        &None,
        envelope(publish_payload(
            PARENT,
            120.0,
            vec![variant("a", 720, 1_000_000, 5_000_000)],
        )),
    )
    .await;
    assert!(ok);
    let reply = recv_text(&mut rx).await;
    assert_eq!(reply["type"], "local-media:ready");
    assert_eq!(reply["localMediaId"], PARENT);
    let snapshot = fanout.recv().await.unwrap();
    assert_eq!(snapshot.value["type"], "room:snapshot");
    assert_eq!(
        snapshot.value["payload"]["structuralRevision"], 2,
        "publish bumps the structural revision"
    );
}
