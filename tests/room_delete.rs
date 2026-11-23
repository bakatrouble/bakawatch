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

use bakawatch_api::routes::rooms::{RoomsState, router};
use bakawatch_api::session::layer::SESSION_COOKIE_NAME;
use bakawatch_auth::sessions::{login_session, test_session};
use bakawatch_realtime::identity::hash_secret;
use bakawatch_realtime::playlist::preview::{PreviewRecord, save_preview};
use bakawatch_schema::room::OwnerKind;
use bakawatch_schema::room::create_room_state;
use bakawatch_store::accounts::{RegisterOutcome, register_account};
use bakawatch_store::admin::AdminBackend;
use bakawatch_store::test_helpers::live_store;
use bakawatch_store::valkey::keys;
use bakawatch_store::{AuditLog, Store};

/// Persist a room like the claim path does: the state record, the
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

async fn indexed(store: &Store, room_id: &str) -> bool {
    store.live.slug_indexed(room_id).await.expect("index read")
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

async fn register(sessions: &MemoryStore, store: &Store, username: &str) -> String {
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
    let store = live_store().await;
    let cookie = register(&sessions, &store, "Owner").await;

    // Owner uid is the session uid; fetch it back through the caller path
    // the same way the unit test did via `account()`.
    put_room(
        &store,
        &create_room_state(
            "my-room",
            &owner_of(&store, "Owner").await,
            OwnerKind::User,
            1,
        ),
    )
    .await;
    let (status, _) = delete(
        app(store.clone(), &sessions),
        "my-room",
        json!({ "confirm": "my-room" }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(!has_state(&store, "my-room").await);
    assert!(!indexed(&store, "my-room").await);
}

async fn owner_of(store: &Store, username: &str) -> String {
    bakawatch_store::accounts::find_account_by_name(&store.accounts, username)
        .await
        .unwrap()
        .expect("registered")
        .uid
}

#[tokio::test]
async fn wrong_confirm_is_400_and_keeps_the_room() {
    let sessions = MemoryStore::default();
    let store = live_store().await;
    let cookie = register(&sessions, &store, "Owner").await;

    put_room(
        &store,
        &create_room_state(
            "my-room",
            &owner_of(&store, "Owner").await,
            OwnerKind::User,
            1,
        ),
    )
    .await;
    let (status, body) = delete(
        app(store.clone(), &sessions),
        "my-room",
        json!({ "confirm": "other-slug" }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        body,
        json!({
            "type": "bakawatch:problem:confirm_mismatch",
            "title": "Bad Request",
            "status": 400,
            "error": "confirm_mismatch",
        })
    );
    assert!(has_state(&store, "my-room").await);
}

#[tokio::test]
async fn admin_deletes_and_writes_audit() {
    let sessions = MemoryStore::default();
    let store = live_store().await;
    let cookie = register(&sessions, &store, "Root").await;
    let admin_uid = owner_of(&store, "Root").await;
    store
        .admin
        .set_site_role(&admin_uid, "admin")
        .await
        .unwrap();

    put_room(
        &store,
        &create_room_state("my-room", "owner-1", OwnerKind::User, 1),
    )
    .await;
    let (status, _) = delete(
        app(store.clone(), &sessions),
        "my-room",
        json!({ "confirm": "my-room" }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(!has_state(&store, "my-room").await);
    // The audit entry goes through the metadata backend (SQL in
    // production), not the room store.
    let audit = audit_entries(&store).await;
    assert_eq!(audit.len(), 1);
    let entry: Value = serde_json::from_str(&audit[0]).expect("audit json");
    assert_eq!(entry["actor"], admin_uid);
    assert_eq!(entry["action"], "room.delete");
    assert_eq!(entry["target"], "my-room");
}

#[tokio::test]
async fn non_owner_non_admin_is_403() {
    let sessions = MemoryStore::default();
    let store = live_store().await;
    let cookie = register(&sessions, &store, "Guest").await;

    put_room(
        &store,
        &create_room_state("my-room", "owner-1", OwnerKind::User, 1),
    )
    .await;
    let (status, body) = delete(
        app(store.clone(), &sessions),
        "my-room",
        json!({ "confirm": "my-room" }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(
        body,
        json!({
            "type": "bakawatch:problem:forbidden",
            "title": "Forbidden",
            "status": 403,
            "error": "forbidden",
        })
    );
    assert!(has_state(&store, "my-room").await);
}

#[tokio::test]
async fn unknown_room_is_404() {
    let sessions = MemoryStore::default();
    let store = live_store().await;
    let cookie = register(&sessions, &store, "Owner").await;
    let (status, body) = delete(
        app(store.clone(), &sessions),
        "no-room",
        json!({ "confirm": "no-room" }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(
        body,
        json!({
            "type": "bakawatch:problem:room_not_found",
            "title": "Not Found",
            "status": 404,
            "error": "room_not_found",
        })
    );
}

#[tokio::test]
async fn anonymous_owner_deletes_with_pair_and_frees_slug() {
    let sessions = MemoryStore::default();
    let store = live_store().await;
    put_room(
        &store,
        &create_room_state("my-room", "anon-1", OwnerKind::Anonymous, 1),
    )
    .await;
    store
        .live
        .set_identity_hash("my-room", "anon-1", &hash_secret("s3cret").unwrap())
        .await
        .expect("identity hash");
    assert_ne!(hash_secret("s3cret").unwrap(), "s3cret");
    let (status, _) = delete(
        app(store.clone(), &sessions),
        "my-room",
        json!({ "identity": {"userId": "anon-1", "userSecret": "s3cret"}, "confirm": "my-room" }),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(!has_state(&store, "my-room").await);
    assert!(
        store
            .live
            .identity_hash("my-room", "anon-1")
            .await
            .expect("identity read")
            .is_none()
    );
    assert!(!indexed(&store, "my-room").await, "slug is free afterwards");
    assert!(
        !has_state(&store, "my-room").await,
        "room is gone afterwards"
    );
}

#[tokio::test]
async fn room_keys_are_gone_after_owner_delete() {
    let sessions = MemoryStore::default();
    let store = live_store().await;
    let cookie = register(&sessions, &store, "Owner").await;

    let uid = owner_of(&store, "Owner").await;
    put_room(
        &store,
        &create_room_state("my-room", &uid, OwnerKind::User, 1),
    )
    .await;
    save_preview(
        &store.live,
        &PreviewRecord {
            preview_id: "p1".to_owned(),
            room_id: "my-room".to_owned(),
            caller_id: uid.clone(),
            entries: vec![],
            truncated: false,
        },
    )
    .await
    .expect("save preview");
    assert!(has_state(&store, "my-room").await);
    let (status, _) = delete(
        app(store.clone(), &sessions),
        "my-room",
        json!({ "confirm": "my-room" }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(!has_state(&store, "my-room").await);
    assert!(
        store
            .live
            .preview_get(&keys::playlist_preview("p1"))
            .await
            .expect("preview read")
            .is_none(),
        "room previews are removed"
    );
}

/// Audit entries, as the admin API reads them.
async fn audit_entries(store: &Store) -> Vec<String> {
    AuditLog::list_audit(&store.audit, 0, 1000)
        .await
        .expect("list audit")
}
