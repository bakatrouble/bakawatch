//! OIDC login end-to-end (A02): a fake IdP over a local test HTTP server.
//!
//! The fake provider speaks just enough OIDC for the real flow: discovery,
//! JWKS (empty — the ID token uses HS256, verified against the client
//! secret per the spec), and a token endpoint that mints an HS256 ID token
//! carrying the pending `nonce`. The app under test uses [`SqlStore`]
//! plus a real `SessionManagerLayer` over [`MemoryStore`], with the same
//! [`SESSION_COOKIE_NAME`] contract as production.
//!
//! The `state` comes from the login redirect URL; the `nonce` is read out
//! of the session backend (the test owns the [`MemoryStore`]), so the fake
//! IdP can mint a token the real verifier accepts. Injection works because
//! discovery and token calls run through the no-proxy
//! [`oidc_client`](bakasync_auth::oidc::oidc_client) against the
//! `http://127.0.0.1:0`-bound server.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented
)]
// Test-only crate: tests fail loudly on bugs instead of threading typed
// errors everywhere (see `Cargo.toml [lints]`).

use std::collections::HashMap;
use std::str::FromStr as _;

use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode};
use serde_json::{Value, json};
use tower::ServiceExt as _;
use tower_sessions::{MemoryStore, SessionManagerLayer, SessionStore, cookie::SameSite};

use bakasync_api::routes::me::{MeConfig, MeState, router as me_router};
use bakasync_api::routes::oidc_routes::{OidcState, router as oidc_router};
use bakasync_api::session::layer::SESSION_COOKIE_NAME;
use bakasync_auth::oidc_flow::OidcConfig;
use bakasync_domain::accounts::AccountStore;
use bakasync_domain::identities::OidcStore;
use bakasync_store::admin::AdminBackend;

use bakasync_auth::test_helpers::{CLIENT_ID, CLIENT_SECRET, FakeIdp, spawn_idp};
use bakasync_store::sql::SqlStore;
use bakasync_store::test_helpers::{live_sql, live_valkey};

fn oidc_config(issuer: &str) -> OidcConfig {
    OidcConfig {
        issuer: issuer.to_owned(),
        client_id: CLIENT_ID.to_owned(),
        client_secret: CLIENT_SECRET.to_owned(),
        redirect_url: "http://app.invalid/api/auth/oidc/callback".to_owned(),
        enabled: true,
    }
}

fn test_app(store: SqlStore, sessions: &MemoryStore, config: OidcConfig) -> axum::Router {
    let layer = SessionManagerLayer::new(sessions.clone())
        .with_name(SESSION_COOKIE_NAME)
        .with_http_only(true)
        .with_same_site(SameSite::Lax)
        .with_secure(false);
    axum::Router::new()
        .nest(
            "/api",
            oidc_router(OidcState::new(store.clone(), config)).merge(me_router(MeState::new(
                store,
                MeConfig {
                    allow_anonymous: true,
                },
            ))),
        )
        .layer(layer)
}

async fn http_get(
    app: axum::Router,
    uri: &str,
    cookie: Option<&str>,
) -> (StatusCode, HeaderMap, HashMap<String, String>, Value) {
    let mut builder = Request::builder().method("GET").uri(uri);
    if let Some(cookie) = cookie {
        builder = builder.header("cookie", cookie);
    }
    let response = app
        .oneshot(builder.body(Body::empty()).unwrap())
        .await
        .unwrap();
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

fn cookie_header(value: &str) -> String {
    format!("{SESSION_COOKIE_NAME}={value}")
}

/// `state` from the login redirect `Location`, and the pending `nonce`
/// from the session backend.
async fn pending_state_and_nonce(
    sessions: &MemoryStore,
    location: &str,
    session_id: &str,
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
    let id = tower_sessions::session::Id::from_str(session_id).expect("session id parses");
    let record = sessions
        .load(&id)
        .await
        .expect("session backend reads")
        .expect("pending login stored");
    let nonce = record.data.get("oidc_nonce").expect("nonce stored").clone();
    (state, nonce.as_str().expect("nonce is a string").to_owned())
}

/// Drive one full login: login redirect → pending state/nonce → callback.
/// Returns the callback status/body plus the login session cookie value.
async fn full_login(
    app: axum::Router,
    sessions: &MemoryStore,
    idp: &FakeIdp,
) -> (StatusCode, Value, String) {
    let (status, headers, cookies, _) = http_get(app.clone(), "/api/auth/oidc/login", None).await;
    assert_eq!(status, StatusCode::FOUND);
    let location = headers
        .get("location")
        .expect("redirect carries location")
        .to_str()
        .unwrap()
        .to_owned();
    // The redirect target is the fake IdP (discovery was injected).
    assert!(
        location.starts_with("http://127.0.0.1:"),
        "location: {location}"
    );
    let session_id = cookies
        .get(SESSION_COOKIE_NAME)
        .expect("pending login sets a session cookie")
        .clone();
    let (state, nonce) = pending_state_and_nonce(sessions, &location, &session_id).await;
    idp.inner.lock().unwrap().nonce = Some(nonce);
    let uri = format!("/api/auth/oidc/callback?code=test-code&state={state}");
    let (status, _, cookies, body) = http_get(app, &uri, Some(&cookie_header(&session_id))).await;
    let session_id = cookies
        .get(SESSION_COOKIE_NAME)
        .cloned()
        .unwrap_or(session_id);
    (status, body, session_id)
}

#[tokio::test]
async fn full_login_creates_account_links_identity_and_starts_session() {
    let idp = FakeIdp::default();
    idp.inner.lock().unwrap().sub = "sub-1".to_owned();
    idp.inner.lock().unwrap().preferred_username = Some("Carol".to_owned());
    let issuer = spawn_idp(idp.clone()).await;

    let valkey = live_valkey().await;
    let store = live_sql(&valkey.store).await;
    let sessions = MemoryStore::default();
    let app = test_app(store.clone(), &sessions, oidc_config(&issuer));

    let (status, body, session_id) = full_login(app.clone(), &sessions, &idp).await;
    assert_eq!(status, StatusCode::OK);
    let uid = body["uid"]
        .as_str()
        .expect("callback returns uid")
        .to_owned();
    assert_eq!(body["username"], json!("Carol"));
    assert_eq!(body["siteRole"], json!("user"));

    // The link row resolves back to the new account.
    let linked = store
        .lookup_identity("oidc", "sub-1")
        .await
        .unwrap()
        .expect("identity linked");
    assert_eq!(linked, uid);
    let row = store.load_account(&uid).await.unwrap().expect("row exists");
    assert!(
        row.password_hash.is_empty(),
        "OIDC-only account has no password"
    );
    assert_eq!(store.load_identities(&uid).await.unwrap(), ["oidc"]);

    // The session cookie from the callback identifies the user on /api/me.
    let (status, _, _, me) =
        http_get(app.clone(), "/api/me", Some(&cookie_header(&session_id))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(me["user"]["id"], json!(uid));
    assert_eq!(me["loginMethods"], json!(["oidc"]));

    // A second login with the same sub but a different name hint finds the
    // same account (link wins; no duplicate, no email merge).
    idp.inner.lock().unwrap().preferred_username = Some("SomeoneElse".to_owned());
    let (status, body, _) = full_login(app, &sessions, &idp).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["uid"], json!(uid));
    assert_eq!(body["username"], json!("Carol"));
}

#[tokio::test]
async fn taken_username_gets_collision_suffix() {
    let idp = FakeIdp::default();
    idp.inner.lock().unwrap().sub = "sub-9".to_owned();
    idp.inner.lock().unwrap().preferred_username = Some("Bob".to_owned());
    let issuer = spawn_idp(idp.clone()).await;

    let valkey = live_valkey().await;
    let store = live_sql(&valkey.store).await;
    // A local "Bob" already owns the name (created directly on the store).
    bakasync_domain::accounts::register_account(&store, "Bob", "hash")
        .await
        .unwrap();
    let sessions = MemoryStore::default();
    let app = test_app(store, &sessions, oidc_config(&issuer));

    let (status, body, _) = full_login(app, &sessions, &idp).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["username"], json!("Bob-2"));
}

#[tokio::test]
async fn disabled_account_cannot_use_oidc_callback() {
    let idp = FakeIdp::default();
    idp.inner.lock().unwrap().sub = "sub-7".to_owned();
    idp.inner.lock().unwrap().preferred_username = Some("Dave".to_owned());
    let issuer = spawn_idp(idp.clone()).await;

    let valkey = live_valkey().await;
    let store = live_sql(&valkey.store).await;
    let sessions = MemoryStore::default();
    let app = test_app(store.clone(), &sessions, oidc_config(&issuer));

    let (status, body, _) = full_login(app.clone(), &sessions, &idp).await;
    assert_eq!(status, StatusCode::OK);
    let uid = body["uid"].as_str().unwrap().to_owned();
    AdminBackend::set_disabled(&store, &uid, true)
        .await
        .unwrap();

    let (status, body, _) = full_login(app, &sessions, &idp).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"], json!("account_disabled"));
}

#[tokio::test]
async fn forged_state_is_rejected() {
    let idp = FakeIdp::default();
    idp.inner.lock().unwrap().sub = "sub-5".to_owned();
    let issuer = spawn_idp(idp.clone()).await;

    let valkey = live_valkey().await;
    let store = live_sql(&valkey.store).await;
    let sessions = MemoryStore::default();
    let app = test_app(store, &sessions, oidc_config(&issuer));

    let (status, headers, cookies, _) = http_get(app.clone(), "/api/auth/oidc/login", None).await;
    assert_eq!(status, StatusCode::FOUND);
    let session_id = cookies
        .get(SESSION_COOKIE_NAME)
        .expect("pending login sets a session cookie")
        .clone();
    let _ = headers;
    let uri = "/api/auth/oidc/callback?code=test-code&state=forged-state";
    let (status, _, _, body) = http_get(app, uri, Some(&cookie_header(&session_id))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], json!("invalid_state"));
}
