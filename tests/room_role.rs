//! `PUT /api/rooms/{id}/participants/{userId}/role` through the public
//! router (mirrors the `PATCH /api/rooms/{id}/settings` coverage in
//! `tests/room_settings.rs`, driven via `oneshot` with a real
//! `SessionManagerLayer` over `MemoryStore`).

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

use bakasync_api::routes::rooms::{RoomsState, router};
use bakasync_api::session::layer::SESSION_COOKIE_NAME;
use bakasync_auth::sessions::{login_session, test_session};
use bakasync_domain::accounts::{RegisterOutcome, register_account};
use bakasync_domain::state::{OwnerKind, Participant, Role, add_participant, create_room_state};
use bakasync_realtime::identity::hash_secret;
use bakasync_store::sql::SqlStore;
use bakasync_store::test_helpers::Kv;
use bakasync_store::test_helpers::{live_sql, live_valkey};
use bakasync_store::valkey::Store;
use bakasync_store::valkey::keys;
use bakasync_ws::WsState;

/// Seed one room like the admission path does: state JSON, `room:index`,
/// and the owner's `user:{uid}:rooms` entry for user-owned rooms.
async fn put_room(kv: &Kv, state: &bakasync_domain::state::RoomState) {
    kv.set(
        &keys::room_state(&state.room_id),
        &serde_json::to_string(state).expect("state serializes"),
    )
    .await;
    kv.sadd(keys::room_index(), &state.room_id).await;
    if state.owner_kind == OwnerKind::User {
        kv.sadd(&keys::user_rooms(&state.owner_id), &state.room_id)
            .await;
    }
}

async fn read_room(kv: &Kv, room_id: &str) -> bakasync_domain::state::RoomState {
    let json = kv
        .get(&keys::room_state(room_id))
        .await
        .unwrap_or_else(|| panic!("room {room_id} stored"));
    serde_json::from_str(&json).expect("state parses")
}

fn app(rooms: Store, accounts: SqlStore, sessions: &MemoryStore) -> axum::Router {
    let layer = SessionManagerLayer::new(sessions.clone())
        .with_name(SESSION_COOKIE_NAME)
        .with_http_only(true)
        .with_same_site(SameSite::Lax)
        .with_secure(false);
    axum::Router::new()
        .nest("/api", router(RoomsState::new(rooms, accounts)))
        .layer(layer)
}

fn app_with_ws(
    rooms: Store,
    accounts: SqlStore,
    sessions: &MemoryStore,
    ws: WsState,
) -> axum::Router {
    let layer = SessionManagerLayer::new(sessions.clone())
        .with_name(SESSION_COOKIE_NAME)
        .with_http_only(true)
        .with_same_site(SameSite::Lax)
        .with_secure(false);
    axum::Router::new()
        .nest("/api", router(RoomsState::new(rooms, accounts).with_ws(ws)))
        .layer(layer)
}

async fn register(sessions: &MemoryStore, accounts: &SqlStore, username: &str) -> (String, String) {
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

async fn put_role(
    app: axum::Router,
    room: &str,
    target: &str,
    body: Value,
    cookie: Option<&str>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method("PUT")
        .uri(format!("/api/rooms/{room}/participants/{target}/role"))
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

fn owner_room_with_guest(owner_uid: &str, guest_uid: &str) -> bakasync_domain::state::RoomState {
    let mut state = create_room_state("room-1", owner_uid, OwnerKind::User, 1);
    add_participant(&mut state, owner_uid, Participant::new(Role::Owner, 1), 1);
    add_participant(&mut state, guest_uid, Participant::new(Role::Guest, 1), 1);
    state
}

#[tokio::test]
async fn owner_promotes_guest_and_fans_out_snapshot_and_admission() {
    let sessions = MemoryStore::default();
    let valkey = live_valkey().await;
    let accounts = live_sql(&valkey.store).await;
    let (cookie, owner_uid) = register(&sessions, &accounts, "Owner").await;
    let (_, guest_uid) = register(&sessions, &accounts, "Guest").await;

    let rooms = valkey.store.clone();
    put_room(&valkey.kv, &owner_room_with_guest(&owner_uid, &guest_uid)).await;

    let ws = WsState::new();
    let mut rx = ws.subscribe();
    let (status, body) = put_role(
        app_with_ws(rooms.clone(), accounts, &sessions, ws),
        "room-1",
        &guest_uid,
        json!({ "role": "moderator" }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["roomId"], "room-1");
    assert_eq!(body["participants"][&guest_uid]["role"], "moderator");
    assert_eq!(
        read_room(&valkey.kv, "room-1").await.participants[&guest_uid].role,
        Role::Moderator
    );
    let mut events = Vec::new();
    while let Ok(event) = rx.try_recv() {
        events.push(event.value);
    }
    assert_eq!(events.len(), 2, "snapshot plus admission_changed");
    assert_eq!(events[0]["type"], "room:snapshot");
    assert_eq!(
        events[0]["payload"]["participants"][&guest_uid]["role"],
        "moderator"
    );
    assert_eq!(events[1]["type"], "room:admission:changed");
}

#[tokio::test]
async fn owner_cannot_change_their_own_entry() {
    let sessions = MemoryStore::default();
    let valkey = live_valkey().await;
    let accounts = live_sql(&valkey.store).await;
    let (cookie, owner_uid) = register(&sessions, &accounts, "Owner").await;
    let (_, guest_uid) = register(&sessions, &accounts, "Guest").await;

    let rooms = valkey.store.clone();
    put_room(&valkey.kv, &owner_room_with_guest(&owner_uid, &guest_uid)).await;

    let (status, body) = put_role(
        app(rooms.clone(), accounts, &sessions),
        "room-1",
        &owner_uid,
        json!({ "role": "guest" }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "cannot_change_owner");
    assert_eq!(
        read_room(&valkey.kv, "room-1").await.participants[&owner_uid].role,
        Role::Owner
    );
}

#[tokio::test]
async fn unknown_target_nacks_target_not_in_room() {
    let sessions = MemoryStore::default();
    let valkey = live_valkey().await;
    let accounts = live_sql(&valkey.store).await;
    let (cookie, owner_uid) = register(&sessions, &accounts, "Owner").await;
    let (_, guest_uid) = register(&sessions, &accounts, "Guest").await;

    let rooms = valkey.store.clone();
    put_room(&valkey.kv, &owner_room_with_guest(&owner_uid, &guest_uid)).await;

    let (status, body) = put_role(
        app(rooms.clone(), accounts, &sessions),
        "room-1",
        "nobody",
        json!({ "role": "moderator" }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"], "target_not_in_room");
}

#[tokio::test]
async fn bad_roles_nack_invalid_payload() {
    let sessions = MemoryStore::default();
    let valkey = live_valkey().await;
    let accounts = live_sql(&valkey.store).await;
    let (cookie, owner_uid) = register(&sessions, &accounts, "Owner").await;
    let (_, guest_uid) = register(&sessions, &accounts, "Guest").await;

    let rooms = valkey.store.clone();
    put_room(&valkey.kv, &owner_room_with_guest(&owner_uid, &guest_uid)).await;

    // `owner` parses but is never assignable by role edit.
    let (status, body) = put_role(
        app(rooms.clone(), accounts.clone(), &sessions),
        "room-1",
        &guest_uid,
        json!({ "role": "owner" }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "invalid_payload");

    // Unknown strings, missing roles, and non-object bodies fail the shape.
    for body in [
        json!({ "role": "superadmin" }),
        json!({}),
        json!({ "role": 42 }),
        json!("moderator"),
    ] {
        let (status, response) = put_role(
            app(rooms.clone(), accounts.clone(), &sessions),
            "room-1",
            &guest_uid,
            body.clone(),
            Some(&cookie),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "rejected {body}");
        assert_eq!(response["error"], "invalid_payload");
    }
    assert_eq!(
        read_room(&valkey.kv, "room-1").await.participants[&guest_uid].role,
        Role::Guest
    );
}

#[tokio::test]
async fn non_owner_sessions_cannot_change_roles() {
    let sessions = MemoryStore::default();
    let valkey = live_valkey().await;
    let accounts = live_sql(&valkey.store).await;
    let (owner_cookie, owner_uid) = register(&sessions, &accounts, "Owner").await;
    let (mod_cookie, mod_uid) = register(&sessions, &accounts, "Mod").await;
    let (guest_cookie, guest_uid) = register(&sessions, &accounts, "Guest").await;

    let rooms = valkey.store.clone();
    let mut state = owner_room_with_guest(&owner_uid, &guest_uid);
    add_participant(
        &mut state,
        &mod_uid,
        Participant::new(Role::Moderator, 1),
        1,
    );
    put_room(&valkey.kv, &state).await;

    // Moderators and guests both read `unauthorized`.
    for cookie in [&mod_cookie, &guest_cookie] {
        let (status, body) = put_role(
            app(rooms.clone(), accounts.clone(), &sessions),
            "room-1",
            &guest_uid,
            json!({ "role": "moderator" }),
            Some(cookie),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body["error"], "unauthorized");
    }
    // No identity at all is `forbidden`, like the delete path.
    let (status, body) = put_role(
        app(rooms.clone(), accounts.clone(), &sessions),
        "room-1",
        &guest_uid,
        json!({ "role": "moderator" }),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"], "forbidden");
    assert_eq!(
        read_room(&valkey.kv, "room-1").await.participants[&guest_uid].role,
        Role::Guest
    );
    let _ = owner_cookie;
}

#[tokio::test]
async fn anonymous_owner_uses_the_browser_kept_pair() {
    let sessions = MemoryStore::default();
    let valkey = live_valkey().await;
    let accounts = live_sql(&valkey.store).await;

    let rooms = valkey.store.clone();
    let mut state = create_room_state("room-1", "anon-1", OwnerKind::Anonymous, 1);
    add_participant(&mut state, "anon-1", Participant::new(Role::Owner, 1), 1);
    add_participant(&mut state, "anon-2", Participant::new(Role::Guest, 1), 1);
    put_room(&valkey.kv, &state).await;
    valkey
        .kv
        .hset(
            &keys::room_identity("room-1"),
            "anon-1",
            &hash_secret("anon-secret").unwrap(),
        )
        .await;
    valkey
        .kv
        .hset(
            &keys::room_identity("room-1"),
            "anon-2",
            &hash_secret("guest-secret").unwrap(),
        )
        .await;

    let pair = json!({ "identity": {"userId": "anon-1", "userSecret": "anon-secret"}, "role": "moderator" });
    let (status, _) = put_role(
        app(rooms.clone(), accounts.clone(), &sessions),
        "room-1",
        "anon-2",
        pair,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        read_room(&valkey.kv, "room-1").await.participants["anon-2"].role,
        Role::Moderator
    );

    // A wrong secret never reaches the role decision.
    let (status, body) = put_role(
        app(rooms.clone(), accounts.clone(), &sessions),
        "room-1",
        "anon-2",
        json!({ "identity": {"userId": "anon-1", "userSecret": "wrong"}, "role": "guest" }),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"], "unauthorized");
    assert_eq!(
        read_room(&valkey.kv, "room-1").await.participants["anon-2"].role,
        Role::Moderator
    );

    // A verified non-owner still reads `unauthorized`.
    let (status, body) = put_role(
        app(rooms.clone(), accounts, &sessions),
        "room-1",
        "anon-2",
        json!({ "identity": {"userId": "anon-2", "userSecret": "guest-secret"}, "role": "moderator" }),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"], "unauthorized");
}

#[tokio::test]
async fn unknown_room_nacks_room_not_found() {
    let sessions = MemoryStore::default();
    let valkey = live_valkey().await;
    let accounts = live_sql(&valkey.store).await;
    let (cookie, _) = register(&sessions, &accounts, "Owner").await;

    let rooms = valkey.store.clone();

    let (status, body) = put_role(
        app(rooms, accounts, &sessions),
        "missing-room",
        "anyone",
        json!({ "role": "moderator" }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"], "room_not_found");
}
