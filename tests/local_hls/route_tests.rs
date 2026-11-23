use super::*;
use bakawatch_schema::room::RoomState;

// --- master route ---

#[tokio::test]
async fn master_lists_variants_with_bandwidth_resolution_uri() {
    let (state, store) = state().await;
    let vt = seed_parent(&store, Some(abr_info())).await;
    state.providers.mark_ready(ROOM, PARENT, OWNER, 7);
    let app = axum::Router::new().nest("/api", local_hls::router(state));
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
    let (state, store) = state().await;
    let vt = seed_parent(&store, None).await;
    state.providers.mark_ready(ROOM, PARENT, OWNER, 7);
    let app = axum::Router::new().nest("/api", local_hls::router(state));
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
    let (state, store) = state().await;
    let vt = seed_parent(&store, Some(abr_info())).await;
    state.providers.mark_ready(ROOM, PARENT, OWNER, 7);
    let app = axum::Router::new().nest("/api", local_hls::router(state));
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
    let (state, store) = state().await;
    let vt = seed_parent(&store, Some(abr_info())).await;
    state.providers.mark_ready(ROOM, PARENT, OWNER, 7);
    let app = axum::Router::new().nest("/api", local_hls::router(state.clone()));
    let (status, _, _) = get(app, &uri("/api/media/local/parent-1/hls/nope", &vt), ip(7)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let app = axum::Router::new().nest("/api", local_hls::router(state));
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
    let (state, store) = state().await;
    let vt = seed_parent(&store, Some(abr_info())).await;
    state.providers.mark_ready(ROOM, PARENT, OWNER, 7);
    assert!(state.providers.mark_unready(ROOM, PARENT, 7));
    let app = axum::Router::new().nest("/api", local_hls::router(state.clone()));
    let (status, _, _) = get(app, &uri("/api/media/local/parent-1/hls", &vt), ip(7)).await;
    assert_eq!(status, StatusCode::GONE);
    // The 410 invalidated the room's viewers, so mint a fresh capability.
    let vt = issue_viewer_capability(&store.media, ROOM, VIEWER)
        .await
        .unwrap();
    let app = axum::Router::new().nest("/api", local_hls::router(state));
    let (status, _, _) = get(app, &uri("/api/media/local/parent-1/hls/v720", &vt), ip(7)).await;
    assert_eq!(status, StatusCode::GONE);
}

// --- inbound publish gate ---

fn envelope(value: Value) -> ClientMessage {
    serde_json::from_value(value).unwrap()
}

async fn recv_text(rx: &mut tokio::sync::mpsc::Receiver<axum::extract::ws::Message>) -> Value {
    use axum::extract::ws::Message;
    match rx.recv().await.unwrap() {
        Message::Text(text) => serde_json::from_str(&text).unwrap(),
        other => panic!("expected text, got {other:?}"),
    }
}

async fn live_ws(room: Option<RoomState>) -> bakawatch_ws::WsState {
    let store = bakawatch_store::test_helpers::live_store().await;
    if let Some(state) = room {
        store.live.put_state(&state).await.unwrap();
    }
    bakawatch_ws::WsState::new(RoomHub::new(store))
}

#[tokio::test]
async fn guest_publish_gets_unauthorized() {
    let state = live_ws(None).await;
    let (tx, mut rx) = tokio::sync::mpsc::channel(8);
    let mut sock = SocketState::new(1);
    let ok = Box::pin(bakawatch_ws::dispatch_inbound_envelope(
        &state,
        &tx,
        &mut sock,
        &None,
        envelope(publish_payload(
            PARENT,
            120.0,
            &[variant("a", 720, 1_000_000, 5_000_000)],
        )),
    ))
    .await;
    assert!(ok);
    let event = recv_text(&mut rx).await;
    assert_eq!(event["type"], "room:error");
    assert_eq!(event["payload"]["code"], "unauthorized");
}

#[tokio::test]
async fn moderator_non_owner_publish_gets_unauthorized() {
    let state = live_ws(Some(create_room_state(
        ROOM,
        OWNER,
        OwnerKind::User,
        1_700_000_000_000,
    )))
    .await;
    // Provider presence names the file owner, not this moderator.
    state.providers().mark_ready(ROOM, PARENT, OWNER, 9);
    let (tx, mut rx) = tokio::sync::mpsc::channel(8);
    let mut sock = SocketState::new(2);
    sock.rooms.insert(ROOM.to_owned());
    sock.user_id = Some("mod-1".to_owned());
    sock.role = Role::Moderator;
    let ok = Box::pin(bakawatch_ws::dispatch_inbound_envelope(
        &state,
        &tx,
        &mut sock,
        &None,
        envelope(publish_payload(
            PARENT,
            120.0,
            &[variant("a", 720, 1_000_000, 5_000_000)],
        )),
    ))
    .await;
    assert!(ok);
    let event = recv_text(&mut rx).await;
    assert_eq!(event["type"], "room:error");
    assert_eq!(event["payload"]["code"], "unauthorized");
}

#[tokio::test]
async fn owner_publish_bumps_revision_fans_snapshot_and_replies_ready() {
    let state = live_ws(Some(create_room_state(
        ROOM,
        OWNER,
        OwnerKind::User,
        1_700_000_000_000,
    )))
    .await;
    state.providers().mark_ready(ROOM, PARENT, OWNER, 7);
    let mut fanout = state.subscribe();
    let (tx, mut rx) = tokio::sync::mpsc::channel(8);
    let mut sock = SocketState::new(7);
    sock.rooms.insert(ROOM.to_owned());
    sock.user_id = Some(OWNER.to_owned());
    sock.role = Role::Owner;
    let ok = Box::pin(bakawatch_ws::dispatch_inbound_envelope(
        &state,
        &tx,
        &mut sock,
        &None,
        envelope(publish_payload(
            PARENT,
            120.0,
            &[variant("a", 720, 1_000_000, 5_000_000)],
        )),
    ))
    .await;
    assert!(ok);
    let reply = recv_text(&mut rx).await;
    assert_eq!(reply["type"], "local-media:ready");
    assert_eq!(reply["localMediaId"], PARENT);
    let snapshot = fanout.recv().await.unwrap();
    assert_eq!(snapshot.value["type"], "room:snapshot");
    assert_eq!(
        snapshot.value["payload"]["state"]["structuralRevision"], 2,
        "publish bumps the structural revision"
    );
}
