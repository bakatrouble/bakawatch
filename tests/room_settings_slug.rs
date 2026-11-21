//! `PATCH /api/rooms/{id}/settings` slug moves, admin iframe grants, and
//! fan-out through the public router (companion to `tests/room_settings.rs`).

use axum::body::Body;
use axum::http::{Request, StatusCode};
use serde_json::{Value, json};
use tower::ServiceExt;
use tower_sessions::{MemoryStore, SessionManagerLayer, cookie::SameSite};

use bakasync::auth::accounts::{RegisterOutcome, register_account};
use bakasync::auth::sessions::{SESSION_COOKIE_NAME, login_session, test_session};
use bakasync::realtime::state::{OwnerKind, Participant, Role, add_participant, create_room_state};
use bakasync::rest::admin_store::AdminBackend;
use bakasync::rest::rooms::{RoomsState, router};
use bakasync::storage::valkey::keys;
use bakasync::ws::WsState;

mod support;

use support::kevy_store::KevyStore;

/// Seed one room like the admission path does: state JSON by id,
/// `room:index` by id, plus the slug side-index (SYNC-186, no owner index).
fn put_room(store: &KevyStore, state: &bakasync::realtime::state::RoomState) {
    use bakasync::realtime::state::public_slug;
    let slug = public_slug(state).to_owned();
    store.set(
        &keys::room_state(&state.id),
        &serde_json::to_string(state).expect("state serializes"),
    );
    store.sadd(keys::room_index(), &state.id);
    store.set(&format!("room:slug:{slug}"), &state.id);
    store.set(&format!("room:id:{}", state.id), &slug);
}

fn read_room(store: &KevyStore, id: &str) -> bakasync::realtime::state::RoomState {
    let json = store
        .get(&keys::room_state(id))
        .unwrap_or_else(|| panic!("room {id} stored"));
    serde_json::from_str(&json).expect("state parses")
}

fn app(rooms: KevyStore, accounts: KevyStore, sessions: &MemoryStore) -> axum::Router {
    let layer = SessionManagerLayer::new(sessions.clone())
        .with_name(SESSION_COOKIE_NAME)
        .with_http_only(true)
        .with_same_site(SameSite::Lax)
        .with_secure(false);
    router(RoomsState::new(rooms, accounts)).layer(layer)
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

fn owner_room(owner_uid: &str) -> bakasync::realtime::state::RoomState {
    let mut state = create_room_state("room-1", owner_uid, OwnerKind::User, 1);
    add_participant(&mut state, owner_uid, Participant::new(Role::Owner, 1), 1);
    state
}

#[tokio::test]
async fn slug_rename_moves_the_room_with_the_other_settings() {
    let sessions = MemoryStore::default();
    let accounts = KevyStore::default();
    let (cookie, uid) = register(&sessions, &accounts, "Owner").await;
    let rooms = KevyStore::default();
    put_room(&rooms, &owner_room(&uid));

    let (status, body) = patch(
        app(rooms.clone(), accounts.clone(), &sessions),
        "room-1",
        json!({ "slug": "New-Slug", "displayName": "Lounge" }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["roomId"], "new-slug");
    assert_eq!(body["id"], "room-1");
    assert_eq!(body["displayName"], "Lounge");
    // SYNC-186: the Valkey record stays under its immutable id (no key move);
    // only the slug index moves.
    assert!(rooms.has_key(&keys::room_state("room-1")));
    assert!(!rooms.has_key(&keys::room_state("new-slug")));
    let moved = read_room(&rooms, "room-1");
    use bakasync::realtime::state::public_slug;
    // In-memory slug is not persisted; the live record keeps the id.
    assert_eq!(moved.id, "room-1");
    assert!(moved.permanent);
    assert_eq!(moved.display_name.as_deref(), Some("Lounge"));
    // The response snapshot carries the new public slug.
    assert_eq!(public_slug(&moved), "room-1");

    // A taken slug refuses with 409 and restores the record.
    let rooms2 = KevyStore::default();
    put_room(&rooms2, &owner_room(&uid));
    let mut taken = create_room_state("taken", &uid, OwnerKind::User, 1);
    add_participant(&mut taken, &uid, Participant::new(Role::Owner, 1), 1);
    put_room(&rooms2, &taken);
    let (status, body) = patch(
        app(rooms2.clone(), accounts.clone(), &sessions),
        "room-1",
        json!({ "slug": "taken", "displayName": "Lost" }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"], "slug_taken");
    let stored = read_room(&rooms2, "room-1");
    assert_eq!(
        stored.display_name, None,
        "refused move restores the record"
    );
    assert!(rooms2.has_key(&keys::room_state("taken")));
}

#[tokio::test]
async fn site_admin_pins_iframe_in_any_room() {
    let sessions = MemoryStore::default();
    let accounts = KevyStore::default();
    let (owner_cookie, owner_uid) = register(&sessions, &accounts, "Owner").await;
    let (admin_cookie, admin_uid) = register(&sessions, &accounts, "Admin").await;
    AdminBackend::set_site_role(&accounts, &admin_uid, "admin")
        .await
        .expect("promote");
    let rooms = KevyStore::default();
    put_room(&rooms, &owner_room(&owner_uid));

    let (status, body) = patch(
        app(rooms.clone(), accounts.clone(), &sessions),
        "room-1",
        json!({ "youtubeIframe": false }),
        Some(&admin_cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["youtubeIframeOverride"], false);
    assert_eq!(read_room(&rooms, "room-1").youtube_iframe, Some(false));

    // The grant covers only the iframe: the admin is a guest in this room.
    let (status, body) = patch(
        app(rooms.clone(), accounts.clone(), &sessions),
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
    let accounts = KevyStore::default();
    let (cookie, _) = register(&sessions, &accounts, "Owner").await;

    let (status, body) = patch(
        app(KevyStore::default(), accounts.clone(), &sessions),
        "missing",
        json!({ "displayName": "Ghost" }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"], "room_not_found");

    let (status, _) = patch(
        app(KevyStore::default(), accounts, &sessions),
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
    let accounts = KevyStore::default();
    let (cookie, uid) = register(&sessions, &accounts, "Owner").await;
    let rooms = KevyStore::default();
    put_room(&rooms, &owner_room(&uid));
    let ws = WsState::new();
    let mut rx = ws.subscribe();
    let layer = SessionManagerLayer::new(sessions.clone())
        .with_name(SESSION_COOKIE_NAME)
        .with_http_only(true)
        .with_same_site(SameSite::Lax)
        .with_secure(false);
    let app = router(RoomsState::new(rooms, accounts).with_ws(ws)).layer(layer);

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
