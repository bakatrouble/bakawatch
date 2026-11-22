//! `POST /api/account/display-name`: set, trim, clear,
//! reject overlong/control-character names, refuse anonymous callers, and
//! surface the name through `GET /api/me` and presence.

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
use tower_sessions::{MemoryStore, SessionManagerLayer, cookie::SameSite};

use bakasync_api::routes::account_routes::{PasswordState, router};
use bakasync_api::routes::auth::AuthConfig;
use bakasync_api::routes::me::{MeConfig, MeState};
use bakasync_api::session::layer::SESSION_COOKIE_NAME;
use bakasync_auth::accounts::{presence_name, validate_account_display_name};
use bakasync_auth::sessions::{login_session, test_session};
use bakasync_domain::accounts::{AccountStore as _, RegisterOutcome, register_account};
use bakasync_store::sql::SqlStore;
use bakasync_store::test_helpers::{live_sql, live_valkey};

fn config() -> AuthConfig {
    AuthConfig {
        local_auth_enabled: true,
        password_min_length: 12,
    }
}

fn test_app(backend: SqlStore, sessions: &MemoryStore) -> axum::Router {
    let layer = SessionManagerLayer::new(sessions.clone())
        .with_name(SESSION_COOKIE_NAME)
        .with_http_only(true)
        .with_same_site(SameSite::Lax)
        .with_secure(false);
    axum::Router::new()
        .nest(
            "/api",
            router(PasswordState::new(backend, sessions.clone(), config())),
        )
        .layer(layer)
}

fn me_app(backend: SqlStore, sessions: &MemoryStore) -> axum::Router {
    let layer = SessionManagerLayer::new(sessions.clone())
        .with_name(SESSION_COOKIE_NAME)
        .with_http_only(true)
        .with_same_site(SameSite::Lax)
        .with_secure(false);
    axum::Router::new()
        .nest(
            "/api",
            bakasync_api::routes::me::router(MeState::new(
                backend,
                MeConfig {
                    allow_anonymous: true,
                },
            )),
        )
        .layer(layer)
}

async fn post(app: axum::Router, body: Value, cookie: Option<&str>) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method("POST")
        .uri("/api/account/display-name")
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
    let json = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    (status, json)
}

async fn get_me(app: axum::Router, cookie: Option<&str>) -> (StatusCode, Value) {
    let mut builder = Request::builder().method("GET").uri("/api/me");
    if let Some(cookie) = cookie {
        builder = builder.header("cookie", cookie);
    }
    let response = app
        .oneshot(builder.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 64 * 1024)
        .await
        .unwrap();
    (status, serde_json::from_slice(&bytes).unwrap())
}

async fn logged_in(backend: &SqlStore, sessions: &MemoryStore, username: &str) -> (String, String) {
    let uid = match register_account(backend, username, "argon2id-hash")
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

#[tokio::test]
async fn unauthenticated_is_refused() {
    let valkey = live_valkey().await;
    let backend = live_sql(&valkey.store).await;
    let sessions = MemoryStore::default();
    let (status, body) = post(
        test_app(backend, &sessions),
        json!({ "displayName": "New Name" }),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"], json!("unauthenticated"));
}

#[tokio::test]
async fn set_trims_and_survives_me() {
    let valkey = live_valkey().await;
    let backend = live_sql(&valkey.store).await;
    let sessions = MemoryStore::default();
    let (cookie, uid) = logged_in(&backend, &sessions, "Alice").await;
    let (status, body) = post(
        test_app(backend.clone(), &sessions),
        json!({ "displayName": "  Cozy Host  " }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["displayName"], json!("Cozy Host"));
    let row = backend.load_account(&uid).await.unwrap().unwrap();
    assert_eq!(row.display_name.as_deref(), Some("Cozy Host"));

    let (status, me) = get_me(me_app(backend, &sessions), Some(&cookie)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(me["user"]["displayName"], json!("Cozy Host"));
    assert_eq!(me["user"]["username"], json!("Alice"));
}

#[tokio::test]
async fn blank_clears_back_to_null() {
    let valkey = live_valkey().await;
    let backend = live_sql(&valkey.store).await;
    let sessions = MemoryStore::default();
    let (cookie, uid) = logged_in(&backend, &sessions, "Bob").await;
    let (status, _) = post(
        test_app(backend.clone(), &sessions),
        json!({ "displayName": "Shown" }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    for clear in [
        json!({ "displayName": "   " }),
        json!({ "displayName": null }),
    ] {
        let (status, body) = post(test_app(backend.clone(), &sessions), clear, Some(&cookie)).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(body["displayName"].is_null(), "{body}");
    }
    let row = backend.load_account(&uid).await.unwrap().unwrap();
    assert_eq!(row.display_name, None);
    let (_, me) = get_me(me_app(backend, &sessions), Some(&cookie)).await;
    assert!(me["user"]["displayName"].is_null(), "{me}");
    assert_eq!(me["user"]["username"], json!("Bob"));
}

#[tokio::test]
async fn too_long_is_rejected_and_stores_nothing() {
    let valkey = live_valkey().await;
    let backend = live_sql(&valkey.store).await;
    let sessions = MemoryStore::default();
    let (cookie, uid) = logged_in(&backend, &sessions, "Cara").await;
    let long = "n".repeat(65);
    let (status, body) = post(
        test_app(backend.clone(), &sessions),
        json!({ "displayName": long }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], json!("invalid_display_name"));
    let row = backend.load_account(&uid).await.unwrap().unwrap();
    assert_eq!(row.display_name, None);
}

#[tokio::test]
async fn control_characters_are_rejected() {
    let valkey = live_valkey().await;
    let backend = live_sql(&valkey.store).await;
    let sessions = MemoryStore::default();
    let (cookie, uid) = logged_in(&backend, &sessions, "Dave").await;
    for bad in ["bad\x07name", "bad\nname", "tab\there"] {
        let (status, body) = post(
            test_app(backend.clone(), &sessions),
            json!({ "displayName": bad }),
            Some(&cookie),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad:?}");
        assert_eq!(body["error"], json!("invalid_display_name"), "{bad:?}");
    }
    let row = backend.load_account(&uid).await.unwrap().unwrap();
    assert_eq!(row.display_name, None);
    // Exactly 64 characters fit.
    let ok = "n".repeat(64);
    let (status, body) = post(
        test_app(backend.clone(), &sessions),
        json!({ "displayName": ok }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["displayName"], json!(ok));
}

#[tokio::test]
async fn validation_trims_clears_and_rejects() {
    assert_eq!(validate_account_display_name(None).unwrap(), None);
    assert_eq!(validate_account_display_name(Some("   ")).unwrap(), None);
    assert_eq!(
        validate_account_display_name(Some("  Hi  ")).unwrap(),
        Some("Hi".to_owned())
    );
    assert!(validate_account_display_name(Some(&"n".repeat(65))).is_err());
    assert!(validate_account_display_name(Some("a\x00b")).is_err());
}

#[tokio::test]
async fn presence_falls_back_to_username() {
    assert_eq!(presence_name(None, "alice"), "alice");
    assert_eq!(presence_name(Some(""), "alice"), "alice");
    assert_eq!(presence_name(Some("   "), "alice"), "alice");
    assert_eq!(presence_name(Some("Dee"), "alice"), "Dee");
    assert_eq!(presence_name(Some("  Dee  "), "alice"), "  Dee  ");
}

#[tokio::test]
async fn me_falls_back_to_username_when_unset() {
    let valkey = live_valkey().await;
    let backend = live_sql(&valkey.store).await;
    let sessions = MemoryStore::default();
    let (cookie, _) = logged_in(&backend, &sessions, "Erin").await;
    let (status, me) = get_me(me_app(backend, &sessions), Some(&cookie)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(me["user"]["displayName"].is_null(), "{me}");
    assert_eq!(me["user"]["username"], json!("Erin"));
}
