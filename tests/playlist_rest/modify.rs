//! Changing and importing items: move, rename, remove, and retry cover
//! not-found and bad-payload cases; import adds entries and enforces the
//! preview binding.

use axum::http::StatusCode;
use serde_json::json;
use tower_sessions::MemoryStore;

use bakasync_realtime::playlist_preview::{PreviewEntry, PreviewRecord, save_preview};
use bakasync_ws::WsState;

use super::helpers::*;
use bakasync_store::test_helpers::{live_sql, live_valkey};

#[tokio::test]
async fn move_rename_remove_and_retry_cover_not_found_and_bad_payload() {
    let sessions = MemoryStore::default();
    let valkey = live_valkey().await;
    let accounts = live_sql(&valkey.store).await;
    let (owner, cookie) = register(&sessions, &accounts, "Owner").await;

    let rooms = valkey.store.clone();
    put_room(
        &valkey.kv,
        &room_with_items(
            "room-1",
            &owner,
            vec![item("item-0", "a"), item("item-1", "b")],
        ),
    )
    .await;
    let build = || app(rooms.clone(), accounts.clone(), &sessions, WsState::new());

    // Move item-0 to the end.
    let (status, body) = call(
        build(),
        "POST",
        "/api/rooms/room-1/playlist/items/item-0/move",
        Some(&cookie),
        json!({"toIndex": 1}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["state"]["playlist"][0]["id"], "item-1");
    assert_eq!(body["state"]["playlist"][1]["id"], "item-0");

    // Unknown item is 404 on every item route.
    for (method, uri) in [
        ("PATCH", "/api/rooms/room-1/playlist/items/missing"),
        ("DELETE", "/api/rooms/room-1/playlist/items/missing"),
        ("POST", "/api/rooms/room-1/playlist/items/missing/move"),
        ("POST", "/api/rooms/room-1/playlist/items/missing/retry"),
    ] {
        let (status, body) = call(
            build(),
            method,
            uri,
            Some(&cookie),
            json!({"name": "x", "toIndex": 0}),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method} {uri}: {body}");
        assert_eq!(body["error"], "item_not_found", "{method} {uri}");
    }

    // Out-of-range destination and blank rename are 400.
    let (status, body) = call(
        build(),
        "POST",
        "/api/rooms/room-1/playlist/items/item-1/move",
        Some(&cookie),
        json!({"toIndex": 9}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    let (status, body) = call(
        build(),
        "PATCH",
        "/api/rooms/room-1/playlist/items/item-1",
        Some(&cookie),
        json!({"name": "  "}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["error"], "invalid_payload");

    // Retry on a ready item is a no-op success (no source URL to re-run).
    let (status, _) = call(
        build(),
        "POST",
        "/api/rooms/room-1/playlist/items/item-1/retry",
        Some(&cookie),
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn import_adds_entries_and_enforces_binding() {
    let sessions = MemoryStore::default();
    let valkey = live_valkey().await;
    let accounts = live_sql(&valkey.store).await;
    let (owner, cookie) = register(&sessions, &accounts, "Owner").await;

    let rooms = valkey.store.clone();
    put_room(&valkey.kv, &room_with_items("room-1", &owner, vec![])).await;
    let record = PreviewRecord {
        preview_id: "preview-1".to_owned(),
        room_id: "room-1".to_owned(),
        caller_id: owner.clone(),
        entries: vec![
            PreviewEntry {
                entry_id: "entry-0".to_owned(),
                index: 0,
                url: "https://example.com/v0.mp4".to_owned(),
                title: "v0".to_owned(),
                duration_secs: None,
                is_live: false,
                duplicate: false,
                unavailable: None,
            },
            PreviewEntry {
                entry_id: "entry-1".to_owned(),
                index: 1,
                url: "https://example.com/v1.mp4".to_owned(),
                title: "v1".to_owned(),
                duration_secs: None,
                is_live: false,
                duplicate: false,
                unavailable: Some("private".to_owned()),
            },
        ],
        truncated: false,
    };
    save_preview(&rooms, &record).await.expect("preview saves");
    let ws = WsState::new();
    let mut rx = ws.subscribe();

    let (status, body) = call(
        app(rooms.clone(), accounts.clone(), &sessions, ws),
        "POST",
        "/api/rooms/room-1/playlist/import",
        Some(&cookie),
        json!({"previewId": "preview-1", "entryIds": ["entry-0", "entry-1", "entry-9"]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["outcome"]["added"].as_array().unwrap().len(), 1);
    assert_eq!(body["outcome"]["added"][0]["entryId"], "entry-0");
    assert_eq!(body["outcome"]["failed"][0]["entryId"], "entry-1");
    assert_eq!(body["outcome"]["skipped"][0]["reason"], "unknown_entry");
    let snapshot = snapshot_of(&mut rx);
    assert_eq!(
        snapshot["payload"]["state"]["playlist"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    // Unknown preview is 404.
    let (status, body) = call(
        app(rooms.clone(), accounts.clone(), &sessions, WsState::new()),
        "POST",
        "/api/rooms/room-1/playlist/import",
        Some(&cookie),
        json!({"previewId": "missing", "entryIds": []}),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(body["error"], "preview_not_found");

    // Malformed body is 400.
    let (status, _) = call(
        app(rooms.clone(), accounts.clone(), &sessions, WsState::new()),
        "POST",
        "/api/rooms/room-1/playlist/import",
        Some(&cookie),
        json!({"previewId": "preview-1"}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // A preview bound to another caller is 403 without leaking the record.
    let (other, other_cookie) = register(&sessions, &accounts, "Other").await;
    let _ = other;
    let (status, body) = call(
        app(rooms, accounts, &sessions, WsState::new()),
        "POST",
        "/api/rooms/room-1/playlist/import",
        Some(&other_cookie),
        json!({"previewId": "preview-1", "entryIds": []}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["error"], "unauthorized");
}
