//! OIDC handler edge cases (A02): disabled config, unreachable IdP,
//! provider errors, and state validation — no valid IdP round-trip needed.
//!
//! The full login flow against a fake IdP lives in `oidc_login.rs`.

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
use axum::extract::{Query, State};
use axum::http::{HeaderMap, Request, StatusCode};
use axum::response::Response;
use serde_json::json;
use tower::ServiceExt as _;
use tower_sessions::{MemoryStore, SessionManagerLayer, cookie::SameSite};

use bakasync_api::routes::oidc_routes::{OidcState, callback, login, router};
use bakasync_api::schema::oidc_routes::CallbackQuery;
use bakasync_api::session::layer::SESSION_COOKIE_NAME;
use bakasync_auth::oidc_flow::{OidcConfig, PendingLogin, save_pending};
use bakasync_auth::sessions::test_session;

use axum::http::header;
use bakasync_store::sql::SqlStore;
use bakasync_store::test_helpers::{live_sql, live_valkey};

fn disabled_state(store: SqlStore) -> OidcState<SqlStore> {
    OidcState::new(
        store,
        OidcConfig {
            issuer: String::new(),
            client_id: String::new(),
            client_secret: String::new(),
            redirect_url: String::new(),
            enabled: false,
        },
    )
}

fn enabled_state(store: SqlStore) -> OidcState<SqlStore> {
    OidcState::new(
        store,
        OidcConfig {
            issuer: "http://idp.invalid".to_owned(),
            client_id: "client".to_owned(),
            client_secret: "secret".to_owned(),
            redirect_url: "http://app.invalid/callback".to_owned(),
            enabled: true,
        },
    )
}

async fn status_of(response: Response) -> (StatusCode, HeaderMap) {
    let status = response.status();
    let headers = response.headers().clone();
    let _ = axum::body::to_bytes(response.into_body(), 64 * 1024).await;
    (status, headers)
}

/// Status, headers and the JSON body (an RFC 9457 problem for every error).
async fn json_of(response: Response) -> (StatusCode, HeaderMap, serde_json::Value) {
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = axum::body::to_bytes(response.into_body(), 64 * 1024)
        .await
        .expect("body reads");
    (
        status,
        headers,
        serde_json::from_slice(&bytes).expect("JSON body"),
    )
}

#[tokio::test]
async fn disabled_login_and_callback_are_404() {
    let valkey = live_valkey().await;
    let store = live_sql(&valkey.store).await;
    let session = test_session(MemoryStore::default());
    let (status, headers) =
        status_of(login(State(disabled_state(store.clone())), session).await).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(headers.get(header::LOCATION).is_none());

    let session = test_session(MemoryStore::default());
    let query = Query(CallbackQuery {
        code: Some("code".to_owned()),
        state: Some("state".to_owned()),
        error: None,
    });
    let (status, headers, body) =
        json_of(callback(State(disabled_state(store.clone())), session, query).await).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(headers[header::CONTENT_TYPE], "application/problem+json");
    assert_eq!(body["type"], json!("bakasync:problem:oidc_disabled"));
    assert_eq!(body["error"], json!("oidc_disabled"));
}

#[tokio::test]
async fn unreachable_idp_is_502() {
    let valkey = live_valkey().await;
    let store = live_sql(&valkey.store).await;
    // Discovery against an unroutable IdP fails fast; nothing is
    // stored and no redirect is issued.
    let session = test_session(MemoryStore::default());
    let (status, headers) =
        status_of(login(State(enabled_state(store.clone())), session.clone()).await).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    assert!(headers.get(header::LOCATION).is_none());
}

#[tokio::test]
async fn callback_rejects_provider_error_and_bad_request() {
    let valkey = live_valkey().await;
    let store = live_sql(&valkey.store).await;
    // IdP-side refusal.
    let session = test_session(MemoryStore::default());
    let query = Query(CallbackQuery {
        code: None,
        state: None,
        error: Some("access_denied".to_owned()),
    });
    let (status, _, body) =
        json_of(callback(State(enabled_state(store.clone())), session, query).await).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["type"], json!("bakasync:problem:oidc_provider_error"));
    assert_eq!(body["error"], json!("oidc_provider_error"));

    // Missing code/state.
    let session = test_session(MemoryStore::default());
    let query = Query(CallbackQuery {
        code: Some("code".to_owned()),
        state: None,
        error: None,
    });
    let (status, _, body) =
        json_of(callback(State(enabled_state(store.clone())), session, query).await).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], json!("invalid_request"));

    // No pending login in the session.
    let session = test_session(MemoryStore::default());
    let query = Query(CallbackQuery {
        code: Some("code".to_owned()),
        state: Some("state".to_owned()),
        error: None,
    });
    let (status, _, body) =
        json_of(callback(State(enabled_state(store.clone())), session, query).await).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], json!("invalid_state"));

    // Wrong state consumes the pending login (no replay).
    let session = test_session(MemoryStore::default());
    save_pending(
        &session,
        &PendingLogin {
            state: "right".to_owned(),
            nonce: "n".to_owned(),
            pkce_verifier: "v".to_owned(),
        },
    )
    .await
    .unwrap();
    let query = Query(CallbackQuery {
        code: Some("code".to_owned()),
        state: Some("wrong".to_owned()),
        error: None,
    });
    let (status, _, body) =
        json_of(callback(State(enabled_state(store.clone())), session, query).await).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], json!("invalid_state"));
}

#[tokio::test]
async fn disabled_config_serves_404_through_router() {
    let valkey = live_valkey().await;
    let store = live_sql(&valkey.store).await;
    let sessions = MemoryStore::default();
    let layer = SessionManagerLayer::new(sessions)
        .with_name(SESSION_COOKIE_NAME)
        .with_http_only(true)
        .with_same_site(SameSite::Lax)
        .with_secure(false);
    let app = axum::Router::new()
        .nest("/api", router(disabled_state(store.clone())))
        .layer(layer);
    for uri in [
        "/api/auth/oidc/login",
        "/api/auth/oidc/callback?code=x&state=y",
    ] {
        let response = app
            .clone()
            .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "uri: {uri}");
    }
}
