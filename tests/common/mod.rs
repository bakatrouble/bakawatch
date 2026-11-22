//! Shared fake-IdP + HTTP harness for the OIDC integration tests.
//!
//! The fake provider speaks just enough OIDC for the real flow: discovery,
//! JWKS (empty — the ID token uses HS256, verified against the client
//! secret per the spec), and a token endpoint that mints an HS256 ID token
//! carrying the pending `nonce`. `state` comes from the login redirect URL;
//! the `nonce` is read out of the session backend (the test owns the
//! [`MemoryStore`]). Discovery and token calls run through the no-proxy
//! [`oidc_client`](bakasync_auth::oidc::oidc_client) against the
//! `http://127.0.0.1:0`-bound server.

use std::collections::HashMap;
use std::str::FromStr as _;

use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode};
use serde_json::{Value, json};
use tower::ServiceExt as _;
use tower_sessions::{MemoryStore, SessionManagerLayer, SessionStore, cookie::SameSite};

#[allow(dead_code)]
#[allow(clippy::duplicate_mod)]
#[path = "../support/kevy_store.rs"]
mod kevy_store;

use bakasync_api::routes::rest::auth::{AuthConfig, AuthState, router as local_router};
use bakasync_api::routes::rest::oidc_routes::{OidcState, router as oidc_router};
use bakasync_api::session::layer::SESSION_COOKIE_NAME;
use bakasync_auth::oidc_flow::OidcConfig;
pub use kevy_store::KevyStore;

pub use bakasync_auth::test_helpers::{CLIENT_ID, CLIENT_SECRET, FakeIdp, spawn_idp};

pub const PASSWORD: &str = "correct-horse-123";

pub fn oidc_config(issuer: &str) -> OidcConfig {
    OidcConfig {
        issuer: issuer.to_owned(),
        client_id: CLIENT_ID.to_owned(),
        client_secret: CLIENT_SECRET.to_owned(),
        redirect_url: "http://app.invalid/api/auth/oidc/callback".to_owned(),
        enabled: true,
    }
}

fn auth_config() -> AuthConfig {
    AuthConfig {
        local_auth_enabled: true,
        password_min_length: 12,
    }
}

pub fn test_app(store: KevyStore, sessions: &MemoryStore, config: OidcConfig) -> axum::Router {
    let layer = SessionManagerLayer::new(sessions.clone())
        .with_name(SESSION_COOKIE_NAME)
        .with_http_only(true)
        .with_same_site(SameSite::Lax)
        .with_secure(false);
    axum::Router::new()
        .nest(
            "/api",
            oidc_router(OidcState::new(store.clone(), config))
                .merge(local_router(AuthState::new(store, auth_config()))),
        )
        .layer(layer)
}

async fn http_roundtrip(
    app: axum::Router,
    request: Request<Body>,
) -> (StatusCode, HeaderMap, HashMap<String, String>, Value) {
    let response = app.oneshot(request).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let mut cookies = HashMap::new();
    for value in &headers.get_all("set-cookie") {
        if let Ok(s) = value.to_str()
            && let Some(pair) = s.split(';').next()
            && let Some((k, v)) = pair.split_once('=')
        {
            cookies.insert(k.trim().to_owned(), v.trim().to_owned());
        }
    }
    let bytes = axum::body::to_bytes(response.into_body(), 256 * 1024)
        .await
        .unwrap();
    let body: Value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    (status, headers, cookies, body)
}

pub fn cookie_header(value: &str) -> String {
    format!("{SESSION_COOKIE_NAME}={value}")
}

pub async fn http_get(
    app: axum::Router,
    uri: &str,
    cookie: Option<&str>,
) -> (StatusCode, HeaderMap, HashMap<String, String>, Value) {
    let mut builder = Request::builder().method("GET").uri(uri);
    if let Some(cookie) = cookie {
        builder = builder.header("cookie", cookie);
    }
    http_roundtrip(app, builder.body(Body::empty()).unwrap()).await
}

pub async fn http_json(
    app: axum::Router,
    method: &str,
    uri: &str,
    cookie: Option<&str>,
    body: Value,
) -> (StatusCode, HeaderMap, HashMap<String, String>, Value) {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json");
    if let Some(cookie) = cookie {
        builder = builder.header("cookie", cookie);
    }
    let request = builder.body(Body::from(body.to_string())).unwrap();
    http_roundtrip(app, request).await
}

async fn pending_state_and_nonce(
    sessions: &MemoryStore,
    location: &str,
    session_value: &str,
) -> (String, String) {
    let query: HashMap<String, String> = url::form_urlencoded::parse(
        location
            .split_once('?')
            .expect("redirect has query")
            .1
            .as_bytes(),
    )
    .into_owned()
    .collect();
    let state = query.get("state").expect("redirect carries state").clone();
    let id = tower_sessions::session::Id::from_str(session_value).expect("session id parses");
    let record = sessions
        .load(&id)
        .await
        .expect("session backend reads")
        .expect("pending login stored");
    let nonce = record.data.get("oidc_nonce").expect("nonce stored").clone();
    (state, nonce.as_str().expect("nonce is a string").to_owned())
}

/// Register a local user over HTTP; returns (uid, cookie header).
pub async fn register(app: axum::Router, username: &str) -> (String, String) {
    let (status, _, cookies, body) = http_json(
        app,
        "POST",
        "/api/auth/register",
        None,
        json!({ "username": username, "password": PASSWORD }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "register {username}: {body}");
    let uid = body["uid"]
        .as_str()
        .expect("register returns uid")
        .to_owned();
    let value = cookies
        .get(SESSION_COOKIE_NAME)
        .expect("register sets a session cookie")
        .clone();
    (uid, cookie_header(&value))
}

/// OIDC login over HTTP (plain login, no link); returns (uid, cookie header).
pub async fn oidc_login(
    app: axum::Router,
    sessions: &MemoryStore,
    idp: &FakeIdp,
) -> (String, String) {
    let (status, headers, cookies, _) = http_get(app.clone(), "/api/auth/oidc/login", None).await;
    assert_eq!(status, StatusCode::FOUND);
    let location = headers["location"].to_str().unwrap().to_owned();
    let value = cookies
        .get(SESSION_COOKIE_NAME)
        .expect("pending login sets a session cookie")
        .clone();
    let (state, nonce) = pending_state_and_nonce(sessions, &location, &value).await;
    idp.inner.lock().unwrap().nonce = Some(nonce);
    let uri = format!("/api/auth/oidc/callback?code=test-code&state={state}");
    let (status, _, cookies, body) = http_get(app, &uri, Some(&cookie_header(&value))).await;
    assert_eq!(status, StatusCode::OK, "callback: {body}");
    let uid = body["uid"]
        .as_str()
        .expect("callback returns uid")
        .to_owned();
    let value = cookies.get(SESSION_COOKIE_NAME).cloned().unwrap_or(value);
    (uid, cookie_header(&value))
}

/// Drive the link flow for a logged-in cookie: GET /link, then the callback
/// with the pending state. Returns the callback status/body.
pub async fn link_flow(
    app: axum::Router,
    sessions: &MemoryStore,
    idp: &FakeIdp,
    cookie: &str,
) -> (StatusCode, Value) {
    let (status, headers, cookies, _) =
        http_get(app.clone(), "/api/auth/oidc/link", Some(cookie)).await;
    assert_eq!(status, StatusCode::FOUND, "link must redirect to the IdP");
    let location = headers["location"].to_str().unwrap().to_owned();
    let old_value = cookie.split_once('=').expect("cookie has a value").1;
    let value = cookies
        .get(SESSION_COOKIE_NAME)
        .cloned()
        .unwrap_or_else(|| old_value.to_owned());
    let (state, nonce) = pending_state_and_nonce(sessions, &location, &value).await;
    idp.inner.lock().unwrap().nonce = Some(nonce);
    let uri = format!("/api/auth/oidc/callback?code=test-code&state={state}");
    let (status, _, _, body) = http_get(app, &uri, Some(&cookie_header(&value))).await;
    (status, body)
}
