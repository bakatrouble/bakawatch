//! Playlist mutations over REST (moved off the socket).
//!
//! Auth decisions (signed-in allowed, anonymous allowed/denied by room role,
//! outsider denied), error codes, and fan-out on success, driven through the
//! public router with a real session layer over `MemoryStore`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented
)]
// Test-only crate: tests fail loudly on bugs instead of threading typed
// errors everywhere (see `Cargo.toml [lints]`).

use axum::body::Body;
use axum::http::{Request, StatusCode};
use clap::Parser as _;
use serde_json::{Value, json};
use tower::ServiceExt as _;
use tower_sessions::{MemoryStore, SessionManagerLayer, cookie::SameSite};

use bakasync_api::routes::rest::playlist::{PlaylistState, router};
use bakasync_api::auth::accounts::{RegisterOutcome, register_account};
use bakasync_api::auth::sessions::{SESSION_COOKIE_NAME, login_session, test_session};
use bakasync_api::config::Cli;
use bakasync_store::valkey::keys;
use bakasync_ws::realtime::identity::hash_secret;
use bakasync_ws::realtime::playlist_preview::{PreviewEntry, PreviewRecord, save_preview};
use bakasync_ws::realtime::state::{OwnerKind, Participant, PlaylistItem, Role, create_room_state};
use bakasync_ws::ws::WsState;

mod support;

use support::kevy_store::KevyStore;

fn serve_config() -> bakasync_api::config::ServeConfig {
    Cli::try_parse_from(["bakasync", "--valkey-url", "redis://127.0.0.1:6379"])
        .expect("serve config parses")
        .serve
}

fn app(rooms: KevyStore, accounts: KevyStore, sessions: &MemoryStore, ws: WsState) -> axum::Router {
    let layer = SessionManagerLayer::new(sessions.clone())
        .with_name(SESSION_COOKIE_NAME)
        .with_http_only(true)
        .with_same_site(SameSite::Lax)
        .with_secure(false);
    router(PlaylistState::new(rooms, accounts, serve_config()).with_ws(ws)).layer(layer)
}

async fn register(
    sessions: &MemoryStore,
    accounts: &KevyStore,
    username: &str,
) -> (String, String) {
    let uid = match register_account(accounts, username, "hash").await.unwrap() {
        RegisterOutcome::Created { uid } => uid,
        RegisterOutcome::NameTaken => panic!("fresh name taken"),
    };
    let session = test_session(sessions.clone());
    login_session(&session, &uid).await.unwrap();
    session.save().await.unwrap();
    (
        uid,
        format!("{SESSION_COOKIE_NAME}={}", session.id().expect("id")),
    )
}

fn put_room(store: &KevyStore, state: &bakasync_ws::realtime::state::RoomState) {
    store.set(
        &keys::room_state(&state.room_id),
        &serde_json::to_string(state).expect("state serializes"),
    );
    store.sadd(keys::room_index(), &state.room_id);
}

fn store_identity(store: &KevyStore, room: &str, user: &str, secret: &str) {
    store.hset(
        &keys::room_identity(room),
        user,
        &hash_secret(secret).unwrap(),
    );
}

fn item(id: &str, name: &str) -> PlaylistItem {
    PlaylistItem {
        id: id.to_owned(),
        name: name.to_owned(),
        source_kind: "remote_url".to_owned(),
        playback_mode: "direct".to_owned(),
        source_url: format!("https://example.com/{id}.mp4"),
        playable_url: format!("https://example.com/{id}.mp4"),
        ingest_status: "ready".to_owned(),
        ..Default::default()
    }
}

fn room_with_items(
    room: &str,
    owner: &str,
    items: Vec<PlaylistItem>,
) -> bakasync_ws::realtime::state::RoomState {
    let mut state = create_room_state(room, owner, OwnerKind::User, 1);
    state.playlist = items;
    state
}

async fn call(
    app: axum::Router,
    method: &str,
    uri: &str,
    cookie: Option<&str>,
    body: Value,
) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json");
    if let Some(cookie) = cookie {
        builder = builder.header("cookie", cookie);
    }
    let response = app
        .oneshot(builder.body(Body::from(body.to_string())).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 256 * 1024)
        .await
        .unwrap();
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).expect("json body")
    };
    (status, body)
}

fn snapshot_of(rx: &mut tokio::sync::broadcast::Receiver<bakasync_ws::ws::FanoutEvent>) -> Value {
    let event = rx.try_recv().expect("snapshot fanned out");
    assert_eq!(event.room_id.as_deref(), Some("room-1"));
    assert_eq!(event.value["type"], "room:snapshot");
    event.value
}

#[tokio::test]
async fn signed_in_owner_rename_ok_and_fans_out() {
    let sessions = MemoryStore::default();
    let accounts = KevyStore::default();
    let (owner, cookie) = register(&sessions, &accounts, "Owner").await;
    let rooms = KevyStore::default();
    put_room(
        &rooms,
        &room_with_items("room-1", &owner, vec![item("item-0", "old")]),
    );
    let ws = WsState::new();
    let mut rx = ws.subscribe();

    let (status, body) = call(
        app(rooms.clone(), accounts, &sessions, ws),
        "PATCH",
        "/api/rooms/room-1/playlist/items/item-0",
        Some(&cookie),
        json!({"name": "new"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["state"]["playlist"][0]["name"], "new");
    assert_eq!(
        body["state"]["structuralRevision"], 2,
        "one bump from the created 1"
    );
    let snapshot = snapshot_of(&mut rx);
    assert_eq!(snapshot["payload"]["state"]["playlist"][0]["name"], "new");
}

#[tokio::test]
async fn anonymous_moderator_remove_ok_guest_forbidden() {
    let sessions = MemoryStore::default();
    let accounts = KevyStore::default();
    let rooms = KevyStore::default();
    let mut state = room_with_items(
        "room-1",
        "owner-1",
        vec![item("item-0", "a"), item("item-1", "b")],
    );
    state
        .participants
        .insert("mod-1".to_owned(), Participant::new(Role::Moderator, 1));
    state
        .participants
        .insert("guest-1".to_owned(), Participant::new(Role::Guest, 1));
    put_room(&rooms, &state);
    for (user, secret) in [("mod-1", "s-mod"), ("guest-1", "s-guest")] {
        store_identity(&rooms, "room-1", user, secret);
    }

    // Moderator removes through the anonymous pair.
    let (status, body) = call(
        app(rooms.clone(), accounts.clone(), &sessions, WsState::new()),
        "DELETE",
        "/api/rooms/room-1/playlist/items/item-0",
        None,
        json!({"identity": {"userId": "mod-1", "userSecret": "s-mod"}}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["state"]["playlist"].as_array().unwrap().len(), 1);

    // Guest with a verified identity is still denied: same rule the WS gate
    // applies, decided through the shared gate function.
    let (status, body) = call(
        app(rooms.clone(), accounts, &sessions, WsState::new()),
        "DELETE",
        "/api/rooms/room-1/playlist/items/item-1",
        None,
        json!({"identity": {"userId": "guest-1", "userSecret": "s-guest"}}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["error"], "unauthorized");
    assert_eq!(body["type"], "bakasync:problem:unauthorized");
}

#[tokio::test]
async fn outsiders_unknown_rooms_and_bad_pairs_are_rejected() {
    let sessions = MemoryStore::default();
    let accounts = KevyStore::default();
    let rooms = KevyStore::default();
    put_room(
        &rooms,
        &room_with_items("room-1", "owner-1", vec![item("item-0", "a")]),
    );
    store_identity(&rooms, "room-1", "mod-1", "s-mod");

    // Verified identity but no participant row: the default join role
    // (guest) denies, like a joined guest socket.
    store_identity(&rooms, "room-1", "stranger", "s-stranger");
    let (status, body) = call(
        app(rooms.clone(), accounts.clone(), &sessions, WsState::new()),
        "PATCH",
        "/api/rooms/room-1/playlist/items/item-0",
        None,
        json!({"name": "x", "identity": {"userId": "stranger", "userSecret": "s-stranger"}}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["error"], "unauthorized");

    // Wrong secret fails closed.
    let (status, body) = call(
        app(rooms.clone(), accounts.clone(), &sessions, WsState::new()),
        "PATCH",
        "/api/rooms/room-1/playlist/items/item-0",
        None,
        json!({"name": "x", "identity": {"userId": "mod-1", "userSecret": "wrong"}}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");

    // No identity at all fails closed.
    let (status, body) = call(
        app(rooms.clone(), accounts.clone(), &sessions, WsState::new()),
        "PATCH",
        "/api/rooms/room-1/playlist/items/item-0",
        None,
        json!({"name": "x"}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");

    // Unknown room is 404 even for a would-be owner.
    let (status, body) = call(
        app(rooms.clone(), accounts, &sessions, WsState::new()),
        "PATCH",
        "/api/rooms/nope/playlist/items/item-0",
        None,
        json!({"name": "x", "identity": {"userId": "mod-1", "userSecret": "s-mod"}}),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(body["error"], "room_not_found");
}

#[tokio::test]
async fn add_local_returns_created_item_and_fans_out() {
    let sessions = MemoryStore::default();
    let accounts = KevyStore::default();
    let (owner, cookie) = register(&sessions, &accounts, "Owner").await;
    let rooms = KevyStore::default();
    put_room(&rooms, &room_with_items("room-1", &owner, vec![]));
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
    let accounts = KevyStore::default();
    let (owner, cookie) = register(&sessions, &accounts, "Owner").await;
    let rooms = KevyStore::default();
    put_room(
        &rooms,
        &room_with_items("room-1", &owner, vec![item("item-0", "a")]),
    );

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
    put_room(&rooms, &full);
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

#[tokio::test]
async fn move_rename_remove_and_retry_cover_not_found_and_bad_payload() {
    let sessions = MemoryStore::default();
    let accounts = KevyStore::default();
    let (owner, cookie) = register(&sessions, &accounts, "Owner").await;
    let rooms = KevyStore::default();
    put_room(
        &rooms,
        &room_with_items(
            "room-1",
            &owner,
            vec![item("item-0", "a"), item("item-1", "b")],
        ),
    );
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
    let accounts = KevyStore::default();
    let (owner, cookie) = register(&sessions, &accounts, "Owner").await;
    let rooms = KevyStore::default();
    put_room(&rooms, &room_with_items("room-1", &owner, vec![]));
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

#[tokio::test]
async fn signed_in_moderator_participant_allowed_stranger_denied() {
    let sessions = MemoryStore::default();
    let accounts = KevyStore::default();
    let (owner, _) = register(&sessions, &accounts, "Owner").await;
    let (moderator, mod_cookie) = register(&sessions, &accounts, "Mod").await;
    let (_, stranger_cookie) = register(&sessions, &accounts, "Stranger").await;
    let rooms = KevyStore::default();
    let mut state = room_with_items("room-1", &owner, vec![item("item-0", "a")]);
    state
        .participants
        .insert(moderator.clone(), Participant::new(Role::Moderator, 1));
    put_room(&rooms, &state);
    let build = || app(rooms.clone(), accounts.clone(), &sessions, WsState::new());

    let (status, _) = call(
        build(),
        "DELETE",
        "/api/rooms/room-1/playlist/items/item-0",
        Some(&mod_cookie),
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // The stranger has no participant row: default guest denies.
    let (status, body) = call(
        build(),
        "PATCH",
        "/api/rooms/room-1/playlist/items/item-0",
        Some(&stranger_cookie),
        json!({"name": "x"}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["error"], "unauthorized");
}
