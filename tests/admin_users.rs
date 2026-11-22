//! Admin user management end-to-end (A07):
//! `GET /api/admin/users`, `PATCH /api/admin/users/{uid}`.
//!
//! HTTP tests run against a wrapper around [`SqlStore`] (account
//! rows plus a recorded audit list) and a real `SessionManagerLayer` over
//! [`MemoryStore`]. Sessions are created directly (register +
//! [`login_session`] + save) and passed as cookies. Login refusal for a
//! disabled account calls the shared A01 [`login`] handler directly. The
//! ignored live-Valkey test needs a real Valkey:
//! `VALKEY_TEST_URL=redis://127.0.0.1:<free port>` (then `docker stop <id>`).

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
use tower_sessions::{MemoryStore, SessionManagerLayer, SessionStore as _, cookie::SameSite};

use bakasync_api::routes::admin::{AdminState, router};
use bakasync_api::routes::auth::{AuthConfig, AuthState, ClientIp, login};
use bakasync_api::schema::auth::LoginRequest;
use bakasync_api::session::layer::SESSION_COOKIE_NAME;
use bakasync_auth::sessions::{login_session, test_session};
use bakasync_domain::accounts::PasswordStore;
use bakasync_domain::accounts::{AccountStore, RegisterOutcome, register_account};
use bakasync_store::AuditLog;
use bakasync_store::admin::AdminBackend;
use bakasync_store::sql::SqlStore;

/// Live Valkey (held for the test) and a SQL store on it: the admin backend.
async fn fresh() -> (bakasync_store::test_helpers::LiveValkey, SqlStore) {
    let valkey = bakasync_store::test_helpers::live_valkey().await;
    let sql = bakasync_store::test_helpers::live_sql(&valkey.store).await;
    (valkey, sql)
}

/// Register `username` and return its uid.
async fn register_user(backend: &SqlStore, username: &str, password_hash: &str) -> String {
    match register_account(backend, username, password_hash)
        .await
        .unwrap()
    {
        RegisterOutcome::Created { uid } => uid,
        RegisterOutcome::NameTaken => panic!("fresh name taken"),
    }
}

/// Audit entries, as the admin API reads them.
async fn audit_entries(backend: &SqlStore) -> Vec<String> {
    AuditLog::list_audit(backend, 0, 1000)
        .await
        .expect("list audit")
}

fn test_app(backend: SqlStore, sessions: &MemoryStore) -> axum::Router {
    let layer = SessionManagerLayer::new(sessions.clone())
        .with_name(SESSION_COOKIE_NAME)
        .with_http_only(true)
        .with_same_site(SameSite::Lax)
        .with_secure(false);
    axum::Router::new()
        .nest("/api", router(AdminState::new(backend, sessions.clone())))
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
async fn cookie_for(backend: &SqlStore, sessions: &MemoryStore, uid: &str) -> (String, String) {
    let session = test_session(sessions.clone());
    login_session(&session, uid).await.unwrap();
    session.save().await.unwrap();
    let sid = session.id().expect("cycle_id assigns an id").to_string();
    PasswordStore::track_session(backend, uid, &sid)
        .await
        .unwrap();
    (format!("{SESSION_COOKIE_NAME}={sid}"), sid)
}

/// Register `username` (local) and return a tracked session cookie + uid.
async fn logged_in(
    backend: &SqlStore,
    sessions: &MemoryStore,
    username: &str,
) -> (String, String, String) {
    let uid = register_user(backend, username, "argon2id-hash").await;
    let (cookie, sid) = cookie_for(backend, sessions, &uid).await;
    (cookie, sid, uid)
}

/// An admin account with a tracked session cookie.
async fn admin(backend: &SqlStore, sessions: &MemoryStore, username: &str) -> (String, String) {
    let (_, _, uid) = logged_in(backend, sessions, username).await;
    AdminBackend::set_site_role(backend, &uid, "admin")
        .await
        .unwrap();
    let (cookie, _) = cookie_for(backend, sessions, &uid).await;
    (cookie, uid)
}

#[path = "admin_users/authz_tests.rs"]
mod authz_tests;
#[path = "admin_users/list_tests.rs"]
mod list_tests;
#[path = "admin_users/patch_tests.rs"]
mod patch_tests;
