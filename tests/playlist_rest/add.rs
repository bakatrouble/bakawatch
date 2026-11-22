//! Adding items: local uploads return the created item, URL adds reject
//! SSRF targets, empty payloads, and full playlists.

use axum::http::StatusCode;
use serde_json::json;
use tower_sessions::MemoryStore;

use bakasync_ws::WsState;

use super::helpers::*;
use bakasync_store::test_helpers::{live_sql, live_valkey};

#[tokio::test]
async fn add_local_returns_created_item_and_fans_out() {
    let sessions = MemoryStore::default();
    let valkey = live_valkey().await;
    let accounts = live_sql(&valkey.store).await;
    let (owner, cookie) = register(&sessions, &accounts, "Owner").await;

    let rooms = valkey.store.clone();
    put_room(&valkey.kv, &room_with_items("room-1", &owner, vec![])).await;
    let ws = WsState::new();
    let mut rx = ws.subscribe();

    let (status, body) = call(
        app(rooms.clone(), accounts.clone(), &sessions, ws),
        "POST",
        "/api/rooms/room-1/playlist/items/local",
        Some(&cookie),
        json!({
            "localMediaId": "550e8400-e29b-41d4-a716-446655440000",
            "name": "clip.mp4",
            "mimeType": "video/mp4",
            "sizeBytes": 1024,
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["sourceKind"], "local_file");
    assert_eq!(body["ingestStatus"], "resolving");
    let snapshot = snapshot_of(&mut rx);
    assert_eq!(
        snapshot["payload"]["state"]["playlist"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    // A bad uuid is a 400 invalid_payload, like the socket decode was.
    let (status, body) = call(
        app(rooms.clone(), accounts.clone(), &sessions, WsState::new()),
        "POST",
        "/api/rooms/room-1/playlist/items/local",
        Some(&cookie),
        json!({
            "localMediaId": "not-a-uuid",
            "name": "clip.mp4",
            "mimeType": "video/mp4",
            "sizeBytes": 1024,
        }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["error"], "invalid_payload");
}

#[tokio::test]
async fn add_url_rejects_ssrf_empty_and_full_playlists() {
    let sessions = MemoryStore::default();
    let valkey = live_valkey().await;
    let accounts = live_sql(&valkey.store).await;
    let (owner, cookie) = register(&sessions, &accounts, "Owner").await;

    let rooms = valkey.store.clone();
    put_room(
        &valkey.kv,
        &room_with_items("room-1", &owner, vec![item("item-0", "a")]),
    )
    .await;

    // Link-local URL: SSRF-gated without touching the network.
    let (status, body) = call(
        app(rooms.clone(), accounts.clone(), &sessions, WsState::new()),
        "POST",
        "/api/rooms/room-1/playlist/items",
        Some(&cookie),
        json!({"url": "http://169.254.169.254/latest/meta-data/"}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["error"], "ssrf_blocked");

    // Empty URL is a bad payload.
    let (status, body) = call(
        app(rooms.clone(), accounts.clone(), &sessions, WsState::new()),
        "POST",
        "/api/rooms/room-1/playlist/items",
        Some(&cookie),
        json!({"url": "   "}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["error"], "invalid_payload");

    // A full playlist conflicts.
    let mut full = room_with_items("room-1", &owner, vec![]);
    for n in 0..50 {
        full.playlist.push(item(&format!("item-{n}"), "x"));
    }
    put_room(&valkey.kv, &full).await;
    let (status, body) = call(
        app(rooms, accounts, &sessions, WsState::new()),
        "POST",
        "/api/rooms/room-1/playlist/items",
        Some(&cookie),
        json!({"url": "https://example.com/v.mp4"}),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"], "playlist_limit");
}
