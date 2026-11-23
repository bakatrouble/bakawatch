//! `PATCH /api/rooms/{id}/settings` slug moves, admin iframe grants, and
//! fan-out through the public router (companion to `tests/room_settings.rs`).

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
use serde_json::{Value, json};
use tower::ServiceExt;
use tower_sessions::{MemoryStore, SessionManagerLayer, cookie::SameSite};

use bakawatch_api::routes::rooms::{RoomsState, router};
use bakawatch_api::session::layer::SESSION_COOKIE_NAME;
use bakawatch_auth::sessions::{login_session, test_session};
use bakawatch_realtime::hub::RoomHub;
use bakawatch_realtime::room::state::add_participant;
use bakawatch_schema::room::create_room_state;
use bakawatch_schema::room::{OwnerKind, Participant, Role};
use bakawatch_store::Store;
use bakawatch_store::accounts::{RegisterOutcome, register_account};
use bakawatch_store::admin::AdminBackend;
use bakawatch_store::test_helpers::live_store;
use bakawatch_ws::WsState;

/// Seed one room like the admission path does: the state record, the
/// `room:index` entry, and the owner's `user:{uid}:rooms` entry for
/// user-owned rooms.
async fn put_room(store: &Store, state: &bakawatch_schema::room::RoomState) {
    store
        .live
        .release_slug(&state.room_id)
        .await
        .expect("release previous record");
    let json = serde_json::to_string(state).expect("state serializes");
    let claimed = store
        .live
        .claim_slug(&state.room_id, &json)
        .await
        .expect("claim slug");
    assert!(claimed, "slug is free for the fixture room");
    let _ = bakawatch_store::RoomRegistry::register_room(
        &store.rooms,
        bakawatch_store::RoomRegistration {
            slug: &state.room_id,
            owner_id: &state.owner_id,
            owner_kind: state.owner_kind,
            permanent: state.permanent,
            display_name: state.display_name.as_deref(),
            now_ms: state.owner_updated_at,
        },
    )
    .await
    .expect("register room");
}

async fn has_state(store: &Store, room_id: &str) -> bool {
    store
        .live
        .get_state(room_id)
        .await
        .expect("read room state")
        .is_some()
}

async fn read_room(store: &Store, room_id: &str) -> bakawatch_schema::room::RoomState {
    store
        .live
        .get_state(room_id)
        .await
        .expect("read room state")
        .unwrap_or_else(|| panic!("room {room_id} stored"))
}

fn app(store: Store, sessions: &MemoryStore) -> axum::Router {
    let layer = SessionManagerLayer::new(sessions.clone())
        .with_name(SESSION_COOKIE_NAME)
        .with_http_only(true)
        .with_same_site(SameSite::Lax)
        .with_secure(false);
    axum::Router::new()
        .nest("/api", router(RoomsState::new(store)))
        .layer(layer)
}

async fn register(sessions: &MemoryStore, store: &Store, username: &str) -> (String, String) {
    let uid = match register_account(&store.accounts, username, "hash")
        .await
        .unwrap()
    {
        RegisterOutcome::Created { uid } => uid,
        RegisterOutcome::NameTaken => panic!("fresh name taken"),
    };
    let session = test_session(sessions.clone());
    login_session(&session, &uid).await.unwrap();
    session.save().await.unwrap();
    (
        format!("{SESSION_COOKIE_NAME}={}", session.id().expect("id")),
        uid,
    )
}

async fn patch(
    app: axum::Router,
    room: &str,
    body: Value,
    cookie: Option<&str>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method("PATCH")
        .uri(format!("/api/rooms/{room}/settings"))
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

fn owner_room(owner_uid: &str) -> bakawatch_schema::room::RoomState {
    let mut state = create_room_state("room-1", owner_uid, OwnerKind::User, 1);
    add_participant(&mut state, owner_uid, Participant::new(Role::Owner, 1), 1);
    state
}

#[tokio::test]
async fn slug_rename_moves_the_room_with_the_other_settings() {
    let sessions = MemoryStore::default();
    let store = live_store().await;
    let (cookie, uid) = register(&sessions, &store, "Owner").await;

    put_room(&store, &owner_room(&uid)).await;

    let (status, body) = patch(
        app(store.clone(), &sessions),
        "room-1",
        json!({ "slug": "New-Slug", "displayName": "Lounge" }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["roomId"], "new-slug");
    assert_eq!(body["displayName"], "Lounge");
    assert!(!has_state(&store, "room-1").await);
    let moved = read_room(&store, "new-slug").await;
    assert_eq!(moved.room_id, "new-slug");
    assert!(moved.permanent);
    assert_eq!(moved.display_name.as_deref(), Some("Lounge"));

    // A taken slug refuses with 409 and restores the record.

    put_room(&store, &owner_room(&uid)).await;
    let mut taken = create_room_state("taken", &uid, OwnerKind::User, 1);
    add_participant(&mut taken, &uid, Participant::new(Role::Owner, 1), 1);
    put_room(&store, &taken).await;
    let (status, body) = patch(
        app(store.clone(), &sessions),
        "room-1",
        json!({ "slug": "taken", "displayName": "Lost" }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"], "slug_taken");
    let stored = read_room(&store, "room-1").await;
    assert_eq!(
        stored.display_name, None,
        "refused move restores the record"
    );
    assert!(has_state(&store, "taken").await);
}

#[tokio::test]
async fn site_admin_pins_iframe_in_any_room() {
    let sessions = MemoryStore::default();
    let store = live_store().await;
    let (owner_cookie, owner_uid) = register(&sessions, &store, "Owner").await;
    let (admin_cookie, admin_uid) = register(&sessions, &store, "Admin").await;
    store
        .admin
        .set_site_role(&admin_uid, "admin")
        .await
        .expect("promote");

    put_room(&store, &owner_room(&owner_uid)).await;

    let (status, body) = patch(
        app(store.clone(), &sessions),
        "room-1",
        json!({ "youtubeIframe": false }),
        Some(&admin_cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["youtubeIframeOverride"], false);
    assert_eq!(
        read_room(&store, "room-1").await.youtube_iframe,
        Some(false)
    );

    // The grant covers only the iframe: the admin is a guest in this room.
    let (status, body) = patch(
        app(store.clone(), &sessions),
        "room-1",
        json!({ "displayName": "Hijack" }),
        Some(&admin_cookie),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"], "unauthorized");
    let _ = owner_cookie;
}

#[tokio::test]
async fn unknown_room_is_404_and_malformed_body_is_400() {
    let sessions = MemoryStore::default();
    let store = live_store().await;
    let (cookie, _) = register(&sessions, &store, "Owner").await;

    let (status, body) = patch(
        app(store.clone(), &sessions),
        "missing",
        json!({ "displayName": "Ghost" }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"], "room_not_found");

    let (status, _) = patch(
        app(store.clone(), &sessions),
        "missing",
        json!([1, 2]),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn success_fans_out_snapshot_and_admission() {
    let sessions = MemoryStore::default();
    let store = live_store().await;
    let (cookie, uid) = register(&sessions, &store, "Owner").await;

    put_room(&store, &owner_room(&uid)).await;
    let ws = WsState::new(RoomHub::new(store.clone()));
    let mut rx = ws.subscribe();
    let layer = SessionManagerLayer::new(sessions.clone())
        .with_name(SESSION_COOKIE_NAME)
        .with_http_only(true)
        .with_same_site(SameSite::Lax)
        .with_secure(false);
    let app = axum::Router::new()
        .nest("/api", router(RoomsState::new(store.clone()).with_ws(ws)))
        .layer(layer);

    let (status, _) = patch(
        app,
        "room-1",
        json!({ "displayName": "Lounge" }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let mut kinds = Vec::new();
    while let Ok(event) = rx.try_recv() {
        kinds.push(event.value["type"].as_str().unwrap_or("").to_owned());
    }
    assert_eq!(kinds, vec!["room:snapshot", "room:admission:changed"]);
}
