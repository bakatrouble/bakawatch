//! Admin user management end-to-end (A07):
//! `GET /api/admin/users`, `PATCH /api/admin/users/{uid}`.
//!
//! HTTP tests run against the live [`Store`] (account rows plus a recorded
//! audit list) and a real `SessionManagerLayer` over the store's session
//! backend. Sessions are created directly (register + [`login_session`] +
//! save) and passed as cookies. Login refusal for a disabled account calls
//! the shared A01 [`login`] handler directly.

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
use tower::ServiceExt as _;
use tower_sessions::{SessionManagerLayer, SessionStore as _, cookie::SameSite};

use bakawatch_api::routes::admin::{AdminState, router};
use bakawatch_api::routes::auth::{AuthConfig, AuthState, ClientIp, login};
use bakawatch_api::session::layer::SESSION_COOKIE_NAME;
use bakawatch_auth::session_store::ValkeySessionStore;
use bakawatch_auth::sessions::{login_session, test_session};
use bakawatch_schema::http::account::auth::LoginRequest;
use bakawatch_store::AuditLog;
use bakawatch_store::Store;
use bakawatch_store::accounts::PasswordStore;
use bakawatch_store::accounts::{AccountStore, RegisterOutcome, register_account};
use bakawatch_store::admin::AdminBackend;

/// A fresh live store: the admin backend.
async fn fresh() -> Store {
    bakawatch_store::test_helpers::live_store().await
}

/// Register `username` and return its uid.
async fn register_user(backend: &Store, username: &str, password_hash: &str) -> String {
    match register_account(&backend.accounts, username, password_hash)
        .await
        .unwrap()
    {
        RegisterOutcome::Created { uid } => uid,
        RegisterOutcome::NameTaken => panic!("fresh name taken"),
    }
}

/// Audit entries, as the admin API reads them.
async fn audit_entries(backend: &Store) -> Vec<String> {
    AuditLog::list_audit(&backend.admin, 0, 1000)
        .await
        .expect("list audit")
}

fn test_app(backend: Store) -> axum::Router {
    let sessions = ValkeySessionStore::new(backend.sessions.clone());
    let layer = SessionManagerLayer::new(sessions.clone())
        .with_name(SESSION_COOKIE_NAME)
        .with_http_only(true)
        .with_same_site(SameSite::Lax)
        .with_secure(false);
    axum::Router::new()
        .nest("/api", router(AdminState::new(backend, sessions)))
        .layer(layer)
}

async fn request(
    app: axum::Router,
    method: &str,
    uri: &str,
    body: Option<serde_json::Value>,
    cookie: Option<&str>,
) -> (StatusCode, serde_json::Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    if body.is_some() {
        builder = builder.header("content-type", "application/json");
    }
    if let Some(cookie) = cookie {
        builder = builder.header("cookie", cookie);
    }
    let body = match body {
        Some(json) => Body::from(json.to_string()),
        None => Body::empty(),
    };
    let response = app.oneshot(builder.body(body).unwrap()).await.unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 256 * 1024)
        .await
        .unwrap();
    let json = if bytes.is_empty() {
        serde_json::Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    (status, json)
}

/// A saved, tracked session cookie for an existing uid.
async fn cookie_for(backend: &Store, uid: &str) -> (String, String) {
    let sessions = ValkeySessionStore::new(backend.sessions.clone());
    let session = test_session(sessions);
    login_session(&session, uid).await.unwrap();
    session.save().await.unwrap();
    let sid = session.id().expect("cycle_id assigns an id").to_string();
    PasswordStore::track_session(&backend.accounts, uid, &sid)
        .await
        .unwrap();
    (format!("{SESSION_COOKIE_NAME}={sid}"), sid)
}

/// Register `username` (local) and return a tracked session cookie + uid.
async fn logged_in(backend: &Store, username: &str) -> (String, String, String) {
    let uid = register_user(backend, username, "argon2id-hash").await;
    let (cookie, sid) = cookie_for(backend, &uid).await;
    (cookie, sid, uid)
}

/// An admin account with a tracked session cookie.
async fn admin(backend: &Store, username: &str) -> (String, String) {
    let (_, _, uid) = logged_in(backend, username).await;
    AdminBackend::set_site_role(&backend.admin, &uid, "admin")
        .await
        .unwrap();
    let (cookie, _) = cookie_for(backend, &uid).await;
    (cookie, uid)
}

#[path = "admin_users/authz_tests.rs"]
mod authz_tests;
#[path = "admin_users/list_tests.rs"]
mod list_tests;
#[path = "admin_users/patch_tests.rs"]
mod patch_tests;
