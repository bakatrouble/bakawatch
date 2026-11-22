//! Local accounts end-to-end (A01): register, login, logout, sessions.
//!
//! HTTP tests run against [`SqlStore`] plus a real
//! `SessionManagerLayer` over [`MemoryStore`]. The ignored
//! `live_valkey_register_login_logout` test needs a real Valkey:
//! `VALKEY_TEST_URL=redis://127.0.0.1:<free port>`, e.g. with
//! `docker run -d --rm -p 127.0.0.1:<free port>:6379 valkey/valkey:9.1-alpine`
//! (then `docker stop <id>`).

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
use axum::http::{HeaderMap, Request, StatusCode};
use tower::ServiceExt;
use tower_sessions::{
    MemoryStore, SessionManagerLayer, SessionStore, cookie::SameSite, session::Id,
};

use bakasync_api::routes::auth::{AuthConfig, AuthState, router};
use bakasync_api::session::layer::SESSION_COOKIE_NAME;
use bakasync_store::admin::AdminBackend;
use bakasync_store::sql::SqlStore;
use bakasync_store::test_helpers::{live_sql, live_valkey};
use bakasync_store::throttle::LOGIN_MAX_FAILS_PER_USER;

fn enabled_config() -> AuthConfig {
    AuthConfig {
        local_auth_enabled: true,
        password_min_length: 12,
    }
}

fn test_app(store: SqlStore, sessions: &MemoryStore, config: AuthConfig) -> axum::Router {
    // Same cookie contract as production (see sessions::session_layer),
    // but over the in-memory store and without Secure (plain-HTTP tests).
    let layer = SessionManagerLayer::new(sessions.clone())
        .with_name(SESSION_COOKIE_NAME)
        .with_http_only(true)
        .with_same_site(SameSite::Lax)
        .with_secure(false);
    axum::Router::new()
        .nest("/api", router(AuthState::new(store, config)))
        .layer(layer)
}

async fn post(
    app: axum::Router,
    uri: &str,
    body: serde_json::Value,
    cookie: Option<&str>,
) -> (StatusCode, HeaderMap, serde_json::Value) {
    let mut builder = Request::builder()
        .method("POST")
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
    let headers = response.headers().clone();
    let bytes = axum::body::to_bytes(response.into_body(), 64 * 1024)
        .await
        .unwrap();
    (status, headers, serde_json::from_slice(&bytes).unwrap())
}

/// First `name=<value>` segment of every `set-cookie` header.
fn cookies(headers: &HeaderMap) -> Vec<String> {
    headers
        .get_all("set-cookie")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .filter_map(|s| s.split(';').next().map(str::to_owned))
        .collect()
}

fn session_cookie(headers: &HeaderMap) -> String {
    cookies(headers)
        .into_iter()
        .find(|c| c.starts_with(&format!("{SESSION_COOKIE_NAME}=")))
        .expect("session cookie must be set")
}

fn session_id(cookie: &str) -> Id {
    cookie
        .split_once('=')
        .expect("name=value cookie")
        .1
        .parse()
        .expect("session id parses")
}

fn register_body(username: &str) -> serde_json::Value {
    serde_json::json!({ "username": username, "password": "long-enough-password" })
}

#[tokio::test]
async fn register_returns_201_and_session_cookie() {
    let valkey = live_valkey().await;
    let sessions = MemoryStore::default();
    let app = test_app(live_sql(&valkey.store).await, &sessions, enabled_config());
    let (status, headers, body) =
        post(app, "/api/auth/register", register_body("Alice"), None).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(body["username"], serde_json::json!("Alice"));
    assert_eq!(body["siteRole"], serde_json::json!("user"));
    let uid = body["uid"].as_str().expect("uid in body");

    // The cookie resolves to a live session holding the uid.
    let cookie = session_cookie(&headers);
    let record = sessions.load(&session_id(&cookie)).await.unwrap().unwrap();
    let stored: String = record.data.get("uid").unwrap().as_str().unwrap().to_owned();
    assert_eq!(stored, uid);
}

#[tokio::test]
async fn register_rejects_duplicate_case_insensitively() {
    let valkey = live_valkey().await;
    let store = live_sql(&valkey.store).await;
    let sessions = MemoryStore::default();
    let (status, _, _) = post(
        test_app(store.clone(), &sessions, enabled_config()),
        "/api/auth/register",
        register_body("Alice"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    for dup in ["Alice", "ALICE", "alice"] {
        let (status, _, body) = post(
            test_app(store.clone(), &sessions, enabled_config()),
            "/api/auth/register",
            register_body(dup),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "duplicate: {dup}");
        assert_eq!(body["error"], serde_json::json!("username_taken"));
    }
}

#[tokio::test]
async fn register_validates_input() {
    let valkey = live_valkey().await;
    let store = live_sql(&valkey.store).await;
    let sessions = MemoryStore::default();
    let cases = [
        ("ab", "long-enough-password", "invalid_username"),
        ("bad name", "long-enough-password", "invalid_username"),
        ("Alice!", "long-enough-password", "invalid_username"),
        ("Carol", "short", "password_too_short"),
    ];
    for (username, password, error) in cases {
        let (status, _, body) = post(
            test_app(store.clone(), &sessions, enabled_config()),
            "/api/auth/register",
            serde_json::json!({ "username": username, "password": password }),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "input: {username:?}");
        assert_eq!(body["error"], serde_json::json!(error));
    }
}

#[tokio::test]
async fn local_auth_disabled_forbids_all_endpoints() {
    let off = AuthConfig {
        local_auth_enabled: false,
        password_min_length: 12,
    };
    let valkey = live_valkey().await;
    let store = live_sql(&valkey.store).await;
    let sessions = MemoryStore::default();
    for uri in ["/api/auth/register", "/api/auth/login", "/api/auth/logout"] {
        let body = if uri == "/api/auth/logout" {
            serde_json::json!({})
        } else {
            register_body("Alice")
        };
        let (status, _, json) = post(
            test_app(store.clone(), &sessions, off.clone()),
            uri,
            body,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{uri}");
        assert_eq!(json["error"], serde_json::json!("local_auth_disabled"));
    }
}

#[tokio::test]
async fn login_success_and_uniform_failure() {
    let valkey = live_valkey().await;
    let store = live_sql(&valkey.store).await;
    let sessions = MemoryStore::default();
    let (status, _, _) = post(
        test_app(store.clone(), &sessions, enabled_config()),
        "/api/auth/register",
        register_body("Bob"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    let login = |password: &str, username: &str| {
        post(
            test_app(store.clone(), &sessions, enabled_config()),
            "/api/auth/login",
            serde_json::json!({ "username": username, "password": password }),
            None,
        )
    };
    let (status, headers, body) = login("long-enough-password", "BOB").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["username"], serde_json::json!("Bob"));
    assert!(session_cookie(&headers).starts_with(&format!("{SESSION_COOKIE_NAME}=")));

    // Unknown user and wrong password are indistinguishable.
    let (s1, _, b1) = login("long-enough-password", "Nobody").await;
    let (s2, _, b2) = login("wrong-password-xyz", "Bob").await;
    assert_eq!(
        (s1, s2),
        (StatusCode::UNAUTHORIZED, StatusCode::UNAUTHORIZED)
    );
    assert_eq!(b1, b2, "uniform error body");
    assert_eq!(b1["error"], serde_json::json!("invalid_credentials"));
}

#[tokio::test]
async fn login_refuses_disabled_account() {
    let valkey = live_valkey().await;
    let store = live_sql(&valkey.store).await;
    let sessions = MemoryStore::default();
    let (status, _, body) = post(
        test_app(store.clone(), &sessions, enabled_config()),
        "/api/auth/register",
        register_body("Dave"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let uid = body["uid"].as_str().unwrap().to_owned();
    AdminBackend::set_disabled(&store, &uid, true)
        .await
        .unwrap();

    let (status, _, body) = post(
        test_app(store.clone(), &sessions, enabled_config()),
        "/api/auth/login",
        serde_json::json!({ "username": "Dave", "password": "long-enough-password" }),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"], serde_json::json!("account_disabled"));
}

#[tokio::test]
async fn throttle_denies_login_after_limit() {
    let valkey = live_valkey().await;
    let store = live_sql(&valkey.store).await;
    let sessions = MemoryStore::default();
    let username = "Throttled";
    for _ in 0..LOGIN_MAX_FAILS_PER_USER {
        let (status, _, body) = post(
            test_app(store.clone(), &sessions, enabled_config()),
            "/api/auth/login",
            serde_json::json!({ "username": username, "password": "wrong-password-xyz" }),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(body["error"], serde_json::json!("invalid_credentials"));
    }
    let (status, headers, body) = post(
        test_app(store, &sessions, enabled_config()),
        "/api/auth/login",
        serde_json::json!({ "username": username, "password": "wrong-password-xyz" }),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(body["error"], serde_json::json!("too_many_attempts"));
    assert_eq!(
        body["type"],
        serde_json::json!("bakasync:problem:too_many_attempts")
    );
    assert!(headers.contains_key("retry-after"));
    let retry_after: u64 = headers["retry-after"]
        .to_str()
        .expect("ascii header")
        .parse()
        .expect("seconds");
    assert!(retry_after > 0);
}

#[tokio::test]
async fn logout_invalidates_the_session() {
    let valkey = live_valkey().await;
    let sessions = MemoryStore::default();
    let app = test_app(live_sql(&valkey.store).await, &sessions, enabled_config());
    let (status, headers, _) = post(app, "/api/auth/register", register_body("Erin"), None).await;
    assert_eq!(status, StatusCode::CREATED);
    let cookie = session_cookie(&headers);
    let id = session_id(&cookie);
    assert!(
        sessions.load(&id).await.unwrap().is_some(),
        "session live before logout"
    );

    let sessions2 = sessions.clone();
    let app = test_app(live_sql(&valkey.store).await, &sessions2, enabled_config());
    let (status, _, body) = post(
        app,
        "/api/auth/logout",
        serde_json::json!({}),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["ok"], serde_json::json!(true));
    assert!(
        sessions.load(&id).await.unwrap().is_none(),
        "session gone after logout"
    );
}

#[path = "auth_local/live_tests.rs"]
mod live_tests;
