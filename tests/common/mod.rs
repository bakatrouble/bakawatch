//! Shared fake-IdP + HTTP harness for the OIDC integration tests.
//!
//! The fake provider speaks just enough OIDC for the real flow: discovery,
//! JWKS (empty — the ID token uses HS256, verified against the client
//! secret per the spec), and a token endpoint that mints an HS256 ID token
//! carrying the pending `nonce`. `state` comes from the login redirect URL;
//! the `nonce` is read out of the session backend (the test owns the
//! [`MemoryStore`]). Discovery and token calls run through the no-proxy
//! [`oidc_client`](bakasync_api::auth::oidc::oidc_client) against the
//! `http://127.0.0.1:0`-bound server.

use std::collections::HashMap;
use std::str::FromStr as _;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::extract::State as AxumState;
use axum::http::{HeaderMap, Request, StatusCode};
use axum::response::Json as AxumJson;
use axum::routing::{get, post};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hmac::{Hmac, KeyInit as _, Mac as _};
use serde_json::{Value, json};
use sha2::Sha256;
use tower::ServiceExt as _;
use tower_sessions::{MemoryStore, SessionManagerLayer, SessionStore, cookie::SameSite};

#[allow(dead_code)]
#[allow(clippy::duplicate_mod)]
#[path = "../support/kevy_store.rs"]
mod kevy_store;

use bakasync_api::auth::oidc_flow::OidcConfig;
use bakasync_api::auth::sessions::SESSION_COOKIE_NAME;
use bakasync_api::routes::rest::auth::{AuthConfig, AuthState, router as local_router};
use bakasync_api::routes::rest::oidc_routes::{OidcState, router as oidc_router};
pub use kevy_store::KevyStore;

pub const CLIENT_ID: &str = "test-client";
pub const CLIENT_SECRET: &str = "test-secret";
pub const PASSWORD: &str = "correct-horse-123";

/// Mutable fake-IdP knobs, shared with the token handler.
#[derive(Debug, Clone, Default)]
pub struct FakeIdp {
    pub inner: Arc<Mutex<FakeIdpInner>>,
}

#[derive(Debug, Default)]
pub struct FakeIdpInner {
    /// Issuer base URL (set once the listener port is known).
    pub issuer: String,
    /// Token subject for the next mint.
    pub sub: String,
    /// `preferred_username` claim for the next mint, if any.
    pub preferred_username: Option<String>,
    /// Pending `nonce` copied from the app session after login.
    pub nonce: Option<String>,
}

/// `GET /.well-known/openid-configuration`.
async fn discovery(AxumState(idp): AxumState<FakeIdp>) -> AxumJson<Value> {
    let base = idp.inner.lock().unwrap().issuer.clone();
    AxumJson(json!({
        "issuer": base,
        "authorization_endpoint": format!("{base}/authorize"),
        "token_endpoint": format!("{base}/token"),
        "userinfo_endpoint": format!("{base}/userinfo"),
        "jwks_uri": format!("{base}/jwks"),
        "response_types_supported": ["code"],
        "subject_types_supported": ["public"],
        "id_token_signing_alg_values_supported": ["HS256"],
    }))
}

/// `GET /jwks`: empty — HS256 verification uses the client secret.
async fn jwks() -> AxumJson<Value> {
    AxumJson(json!({ "keys": [] }))
}

/// `POST /token`: mint an HS256 ID token for the configured subject.
async fn token(AxumState(idp): AxumState<FakeIdp>) -> AxumJson<Value> {
    let inner = idp.inner.lock().unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let mut claims = serde_json::Map::new();
    claims.insert("iss".to_owned(), json!(inner.issuer));
    claims.insert("aud".to_owned(), json!(CLIENT_ID));
    claims.insert("sub".to_owned(), json!(inner.sub));
    claims.insert("iat".to_owned(), json!(now));
    claims.insert("exp".to_owned(), json!(now + 3600));
    if let Some(nonce) = &inner.nonce {
        claims.insert("nonce".to_owned(), json!(nonce));
    }
    if let Some(name) = &inner.preferred_username {
        claims.insert("preferred_username".to_owned(), json!(name));
    }
    AxumJson(json!({
        "access_token": "fake-access-token",
        "token_type": "Bearer",
        "expires_in": 3600,
        "id_token": hs256_jwt(CLIENT_SECRET, &Value::Object(claims)),
    }))
}

fn hs256_jwt(secret: &str, claims: &Value) -> String {
    let b64 = |bytes: &[u8]| URL_SAFE_NO_PAD.encode(bytes);
    let signing_input = format!(
        "{}.{}",
        b64(br#"{"alg":"HS256","typ":"JWT"}"#),
        b64(claims.to_string().as_bytes())
    );
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC takes any key");
    mac.update(signing_input.as_bytes());
    format!("{signing_input}.{}", b64(&mac.finalize().into_bytes()))
}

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

/// Spawn the fake IdP on 127.0.0.1:0; returns its issuer base URL.
pub async fn spawn_idp(idp: FakeIdp) -> String {
    let app = axum::Router::new()
        .route("/.well-known/openid-configuration", get(discovery))
        .route("/jwks", get(jwks))
        .route("/token", post(token))
        .with_state(idp.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    idp.inner.lock().unwrap().issuer = base.clone();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    base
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
