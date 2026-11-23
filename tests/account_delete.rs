//! `DELETE /api/account`: refused while the user owns rooms
//! (listing them), wrong password/typed name refused with nothing removed,
//! success removes the account, its sessions, and blocks future logins.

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
use tower::ServiceExt as _;
use tower_sessions::{SessionManagerLayer, SessionStore as _, cookie::SameSite};

use bakawatch_api::routes::account_routes::{PasswordState, router};
use bakawatch_api::routes::auth::AuthConfig;
use bakawatch_api::session::layer::SESSION_COOKIE_NAME;
use bakawatch_auth::local;
use bakawatch_auth::session_store::ValkeySessionStore;
use bakawatch_auth::sessions::{login_session, test_session};
use bakawatch_schema::room::OwnerKind;
use bakawatch_store::Store;
use bakawatch_store::accounts::AccountRepo;
use bakawatch_store::accounts::{AccountStore, RegisterOutcome, register_account};
use bakawatch_store::test_helpers::live_store;
use bakawatch_store::{RoomRegistration, RoomRegistry};

fn config() -> AuthConfig {
    AuthConfig {
        local_auth_enabled: true,
        password_min_length: 8,
    }
}

fn test_app(backend: Store) -> axum::Router {
    let sessions = ValkeySessionStore::new(backend.sessions.clone());
    let layer = SessionManagerLayer::new(sessions.clone())
        .with_name(SESSION_COOKIE_NAME)
        .with_http_only(true)
        .with_same_site(SameSite::Lax)
        .with_secure(false);
    axum::Router::new()
        .nest(
            "/api",
            router(PasswordState::new(backend, sessions, config())),
        )
        .layer(layer)
}

async fn delete(
    app: axum::Router,
    body: Option<Value>,
    cookie: Option<&str>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder().method("DELETE").uri("/api/account");
    if body.is_some() {
        builder = builder.header("content-type", "application/json");
    }
    if let Some(cookie) = cookie {
        builder = builder.header("cookie", cookie);
    }
    let raw = match body {
        Some(json) => Body::from(json.to_string()),
        None => Body::empty(),
    };
    let response = app.oneshot(builder.body(raw).unwrap()).await.unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 64 * 1024)
        .await
        .unwrap();
    let json = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    (status, json)
}

async fn local_user(backend: &Store, username: &str, password: &str) -> (String, String) {
    let hash = local::hash_password(password).unwrap();
    let uid = match register_account(&backend.accounts, username, &hash)
        .await
        .unwrap()
    {
        RegisterOutcome::Created { uid } => uid,
        RegisterOutcome::NameTaken => panic!("fresh name taken"),
    };
    let session = test_session(ValkeySessionStore::new(backend.sessions.clone()));
    login_session(&session, &uid).await.unwrap();
    session.save().await.unwrap();
    (
        format!("{SESSION_COOKIE_NAME}={}", session.id().expect("id")),
        uid,
    )
}

async fn oidc_user(backend: &Store, username: &str) -> (String, String) {
    let uid = match register_account(&backend.accounts, username, "")
        .await
        .unwrap()
    {
        RegisterOutcome::Created { uid } => uid,
        RegisterOutcome::NameTaken => panic!("fresh name taken"),
    };
    let session = test_session(ValkeySessionStore::new(backend.sessions.clone()));
    login_session(&session, &uid).await.unwrap();
    session.save().await.unwrap();
    (
        format!("{SESSION_COOKIE_NAME}={}", session.id().expect("id")),
        uid,
    )
}

fn sid_of(cookie: &str) -> tower_sessions::session::Id {
    cookie
        .split_once('=')
        .expect("name=value cookie")
        .1
        .parse()
        .expect("session id parses")
}

#[tokio::test]
async fn unauthenticated_is_refused() {
    let backend = live_store().await;
    let _sessions = ValkeySessionStore::new(backend.sessions.clone());
    let (status, body) = delete(
        test_app(backend),
        Some(json!({ "currentPassword": "x" })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"], json!("unauthenticated"));
}

#[tokio::test]
async fn owned_room_blocks_deletion_and_removes_nothing() {
    let backend = live_store().await;
    let sessions = ValkeySessionStore::new(backend.sessions.clone());
    let (cookie, uid) = local_user(&backend, "Owner", "correct-horse-1").await;
    RoomRegistry::register_room(
        &backend.rooms,
        RoomRegistration {
            slug: "owned-room",
            owner_id: &uid,
            owner_kind: OwnerKind::User,
            permanent: true,
            display_name: None,
            now_ms: 1_700_000_000_000,
        },
    )
    .await
    .unwrap()
    .expect("room registers");
    let (status, body) = delete(
        test_app(backend.clone()),
        Some(json!({ "currentPassword": "correct-horse-1" })),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], json!("owned_rooms"));
    assert_eq!(body["rooms"], json!(["owned-room"]));
    // Nothing removed: the row, the room, and the session all survive.
    assert!(
        AccountStore::load_account(&backend.accounts, &uid)
            .await
            .unwrap()
            .is_some()
    );
    assert!(
        RoomRegistry::find_room(&backend.rooms, "owned-room")
            .await
            .unwrap()
            .is_some()
    );
    assert!(sessions.load(&sid_of(&cookie)).await.unwrap().is_some());
}

#[tokio::test]
async fn wrong_password_is_refused_and_deletes_nothing() {
    let backend = live_store().await;
    let sessions = ValkeySessionStore::new(backend.sessions.clone());
    let (cookie, uid) = local_user(&backend, "Local", "correct-horse-2").await;
    let hash_before = AccountRepo::password_hash(&backend.accounts, &uid)
        .await
        .unwrap()
        .unwrap();
    let (status, body) = delete(
        test_app(backend.clone()),
        Some(json!({ "currentPassword": "wrong-password" })),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"], json!("invalid_current_password"));
    let row = AccountStore::load_account(&backend.accounts, &uid)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(row.password_hash, hash_before);
    assert!(sessions.load(&sid_of(&cookie)).await.unwrap().is_some());
}

#[tokio::test]
async fn wrong_typed_name_is_refused_for_oidc_only() {
    let backend = live_store().await;
    let sessions = ValkeySessionStore::new(backend.sessions.clone());
    let (cookie, uid) = oidc_user(&backend, "OidcUser").await;
    for bad in [json!({}), json!({ "typedUsername": "someone-else" })] {
        let (status, body) = delete(test_app(backend.clone()), Some(bad), Some(&cookie)).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
        assert_eq!(body["error"], json!("confirmation_mismatch"), "{body}");
    }
    assert!(
        AccountStore::load_account(&backend.accounts, &uid)
            .await
            .unwrap()
            .is_some()
    );
    assert!(sessions.load(&sid_of(&cookie)).await.unwrap().is_some());
}

#[tokio::test]
async fn web_and_server_check_the_typed_name() {
    // The server compares case-insensitively after trimming, like the web
    // confirmation dialog does before enabling Delete.
    let backend = live_store().await;
    let _sessions = ValkeySessionStore::new(backend.sessions.clone());
    let (cookie, uid) = oidc_user(&backend, "CaseUser").await;
    let (status, _) = delete(
        test_app(backend.clone()),
        Some(json!({ "typedUsername": "  caseuser " })),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        AccountStore::load_account(&backend.accounts, &uid)
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn success_removes_account_and_sessions() {
    let backend = live_store().await;
    let sessions = ValkeySessionStore::new(backend.sessions.clone());
    let (cookie, uid) = local_user(&backend, "Gone", "correct-horse-3").await;
    // A second live session proves revocation covers every session.
    let other = test_session(ValkeySessionStore::new(backend.sessions.clone()));
    login_session(&other, &uid).await.unwrap();
    other.save().await.unwrap();
    let other_id = other.id().expect("id");
    let other_cookie = format!("{SESSION_COOKIE_NAME}={other_id}");
    // Both sessions are tracked in the index, like real logins.
    for sid in [sid_of(&cookie).to_string(), other_id.to_string()] {
        bakawatch_store::accounts::PasswordStore::track_session(&backend.accounts, &uid, &sid)
            .await
            .unwrap();
    }

    let (status, body) = delete(
        test_app(backend.clone()),
        Some(json!({ "currentPassword": "correct-horse-3" })),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["ok"], json!(true));
    // The row, the name key, and the uid index are gone.
    assert!(
        AccountStore::load_account(&backend.accounts, &uid)
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(
        AccountRepo::find_by_username(&backend.accounts, "Gone")
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        AccountRepo::find_by_username(&backend.accounts, "gone")
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        AccountRepo::password_hash(&backend.accounts, &uid)
            .await
            .unwrap(),
        None
    );
    // Every session record is gone, including the caller's.
    assert!(sessions.load(&sid_of(&cookie)).await.unwrap().is_none());
    assert!(sessions.load(&other_id).await.unwrap().is_none());
    let _ = other_cookie;
}

#[tokio::test]
async fn deleted_user_cannot_log_in_again() {
    let backend = live_store().await;
    let _sessions = ValkeySessionStore::new(backend.sessions.clone());
    let (cookie, _) = local_user(&backend, "Temp", "correct-horse-4").await;
    let (status, _) = delete(
        test_app(backend.clone()),
        Some(json!({ "currentPassword": "correct-horse-4" })),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    // The name key is freed: lookup misses, so a login would get the
    // uniform invalid-credentials denial instead of a row.
    assert_eq!(
        AccountRepo::find_by_username(&backend.accounts, "Temp")
            .await
            .unwrap(),
        None
    );
    // And the username can be claimed again by a fresh account.
    match register_account(&backend.accounts, "Temp", "new-hash")
        .await
        .unwrap()
    {
        RegisterOutcome::Created { .. } => {}
        RegisterOutcome::NameTaken => panic!("name key must be freed"),
    }
}
