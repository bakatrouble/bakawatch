//! `DELETE /api/rooms/{id}` through the public router (mirrors the
//! former `src/routes/rooms/tests.rs` handler unit tests, now driven via
//! `oneshot` with a real `SessionManagerLayer` over `MemoryStore`).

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
use bakasync_domain::state::{OwnerKind, create_room_state};
use bakasync_realtime::identity::hash_secret;
use bakasync_store::admin::AdminBackend;
use bakasync_store::sql::SqlStore;
use bakasync_store::test_helpers::Kv;
use bakasync_store::test_helpers::{live_sql, live_valkey};
use bakasync_store::valkey::Store;
use bakasync_store::valkey::keys;

/// Persist a room like the claim path does: state JSON, `room:index`,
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

async fn indexed(kv: &Kv, room_id: &str) -> bool {
    kv.set_members(keys::room_index())
        .await
        .contains(&room_id.to_owned())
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

async fn register(sessions: &MemoryStore, accounts: &SqlStore, username: &str) -> String {
    let uid = match register_account(accounts, username, "hash").await.unwrap() {
        RegisterOutcome::Created { uid } => uid,
        RegisterOutcome::NameTaken => panic!("fresh name taken"),
    };
    let session = test_session(sessions.clone());
    login_session(&session, &uid).await.unwrap();
    session.save().await.unwrap();
    format!("{SESSION_COOKIE_NAME}={}", session.id().expect("id"))
}

async fn delete(
    app: axum::Router,
    room: &str,
    body: Value,
    cookie: Option<&str>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method("DELETE")
        .uri(format!("/api/rooms/{room}"))
        .header("content-type", "application/json");
    if let Some(cookie) = cookie {
        builder = builder.header("cookie", cookie);
    }
    let response = app
        .oneshot(builder.body(Body::from(body.to_string())).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 64 * 1024)
        .await
        .unwrap();
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).expect("json body")
    };
    (status, body)
}

#[tokio::test]
async fn owner_deletes_with_correct_confirm() {
    let sessions = MemoryStore::default();
    let valkey = live_valkey().await;
    let accounts = live_sql(&valkey.store).await;
    let cookie = register(&sessions, &accounts, "Owner").await;

    let rooms = valkey.store.clone();
    // Owner uid is the session uid; fetch it back through the caller path
    // the same way the unit test did via `account()`.
    put_room(
        &valkey.kv,
        &create_room_state(
            "my-room",
            &owner_of(&accounts, "Owner").await,
            OwnerKind::User,
            1,
        ),
    )
    .await;
    let (status, _) = delete(
        app(rooms.clone(), accounts, &sessions),
        "my-room",
        json!({ "confirm": "my-room" }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(!valkey.kv.has_key(&keys::room_state("my-room")).await);
    assert!(!indexed(&valkey.kv, "my-room").await);
}

async fn owner_of(accounts: &SqlStore, username: &str) -> String {
    bakasync_domain::accounts::find_account_by_name(accounts, username)
        .await
        .unwrap()
        .expect("registered")
        .uid
}

#[tokio::test]
async fn wrong_confirm_is_400_and_keeps_the_room() {
    let sessions = MemoryStore::default();
    let valkey = live_valkey().await;
    let accounts = live_sql(&valkey.store).await;
    let cookie = register(&sessions, &accounts, "Owner").await;

    let rooms = valkey.store.clone();
    put_room(
        &valkey.kv,
        &create_room_state(
            "my-room",
            &owner_of(&accounts, "Owner").await,
            OwnerKind::User,
            1,
        ),
    )
    .await;
    let (status, body) = delete(
        app(rooms.clone(), accounts, &sessions),
        "my-room",
        json!({ "confirm": "other-slug" }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        body,
        json!({
            "type": "bakasync:problem:confirm_mismatch",
            "title": "Bad Request",
            "status": 400,
            "error": "confirm_mismatch",
        })
    );
    assert!(valkey.kv.has_key(&keys::room_state("my-room")).await);
}

#[tokio::test]
async fn admin_deletes_and_writes_audit() {
    let sessions = MemoryStore::default();
    let valkey = live_valkey().await;
    let accounts = live_sql(&valkey.store).await;
    let cookie = register(&sessions, &accounts, "Root").await;
    let admin_uid = owner_of(&accounts, "Root").await;
    AdminBackend::set_site_role(&accounts, &admin_uid, "admin")
        .await
        .unwrap();

    let rooms = valkey.store.clone();
    put_room(
        &valkey.kv,
        &create_room_state("my-room", "owner-1", OwnerKind::User, 1),
    )
    .await;
    let (status, _) = delete(
        app(rooms.clone(), accounts.clone(), &sessions),
        "my-room",
        json!({ "confirm": "my-room" }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(!valkey.kv.has_key(&keys::room_state("my-room")).await);
    // The audit entry goes through the metadata backend (SQL in
    // production), not the room store.
    let audit = audit_entries(&accounts).await;
    assert_eq!(audit.len(), 1);
    let entry: Value = serde_json::from_str(&audit[0]).expect("audit json");
    assert_eq!(entry["actor"], admin_uid);
    assert_eq!(entry["action"], "room.delete");
    assert_eq!(entry["target"], "my-room");
}

#[tokio::test]
async fn non_owner_non_admin_is_403() {
    let sessions = MemoryStore::default();
    let valkey = live_valkey().await;
    let accounts = live_sql(&valkey.store).await;
    let cookie = register(&sessions, &accounts, "Guest").await;

    let rooms = valkey.store.clone();
    put_room(
        &valkey.kv,
        &create_room_state("my-room", "owner-1", OwnerKind::User, 1),
    )
    .await;
    let (status, body) = delete(
        app(rooms.clone(), accounts, &sessions),
        "my-room",
        json!({ "confirm": "my-room" }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(
        body,
        json!({
            "type": "bakasync:problem:forbidden",
            "title": "Forbidden",
            "status": 403,
            "error": "forbidden",
        })
    );
    assert!(valkey.kv.has_key(&keys::room_state("my-room")).await);
}

#[tokio::test]
async fn unknown_room_is_404() {
    let sessions = MemoryStore::default();
    let valkey = live_valkey().await;
    let accounts = live_sql(&valkey.store).await;
    let cookie = register(&sessions, &accounts, "Owner").await;
    let (status, body) = delete(
        app(valkey.store.clone(), accounts, &sessions),
        "no-room",
        json!({ "confirm": "no-room" }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(
        body,
        json!({
            "type": "bakasync:problem:room_not_found",
            "title": "Not Found",
            "status": 404,
            "error": "room_not_found",
        })
    );
}

#[tokio::test]
async fn anonymous_owner_deletes_with_pair_and_frees_slug() {
    let sessions = MemoryStore::default();
    let valkey = live_valkey().await;
    let rooms = valkey.store.clone();
    put_room(
        &valkey.kv,
        &create_room_state("my-room", "anon-1", OwnerKind::Anonymous, 1),
    )
    .await;
    valkey
        .kv
        .hset(
            &keys::room_identity("my-room"),
            "anon-1",
            &hash_secret("s3cret").unwrap(),
        )
        .await;
    assert_ne!(hash_secret("s3cret").unwrap(), "s3cret");
    let (status, _) = delete(
        app(rooms.clone(), live_sql(&valkey.store).await, &sessions),
        "my-room",
        json!({ "identity": {"userId": "anon-1", "userSecret": "s3cret"}, "confirm": "my-room" }),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(!valkey.kv.has_key(&keys::room_state("my-room")).await);
    assert!(!valkey.kv.has_key(&keys::room_identity("my-room")).await);
    assert!(
        !indexed(&valkey.kv, "my-room").await,
        "slug is free afterwards"
    );
    assert!(
        !valkey.kv.has_key(&keys::room_state("my-room")).await,
        "room is gone afterwards"
    );
}

#[tokio::test]
async fn room_keys_are_gone_after_owner_delete() {
    let sessions = MemoryStore::default();
    let valkey = live_valkey().await;
    let accounts = live_sql(&valkey.store).await;
    let cookie = register(&sessions, &accounts, "Owner").await;

    let rooms = valkey.store.clone();
    let uid = owner_of(&accounts, "Owner").await;
    put_room(
        &valkey.kv,
        &create_room_state("my-room", &uid, OwnerKind::User, 1),
    )
    .await;
    valkey
        .kv
        .set(
            &keys::playlist_preview("p1"),
            &serde_json::to_value(create_room_state("my-room", &uid, OwnerKind::User, 1))
                .expect("state json")
                .to_string(),
        )
        .await;
    valkey
        .kv
        .sadd(&keys::playlist_room_previews("my-room"), "p1")
        .await;
    assert!(valkey.kv.has_key(&keys::room_state("my-room")).await);
    let (status, _) = delete(
        app(rooms.clone(), accounts, &sessions),
        "my-room",
        json!({ "confirm": "my-room" }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(!valkey.kv.has_key(&keys::room_state("my-room")).await);
    assert!(
        !valkey.kv.has_key(&keys::playlist_preview("p1")).await,
        "room previews are removed"
    );
}

/// Audit entries, as the admin API reads them.
async fn audit_entries(store: &SqlStore) -> Vec<String> {
    bakasync_store::AuditLog::list_audit(store, 0, 1000)
        .await
        .expect("list audit")
}
