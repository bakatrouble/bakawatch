//! `GET /api/me` through the public router (mirrors the former
//! `src/routes/me.rs` handler unit tests, now driven via `oneshot` with a
//! real `SessionManagerLayer` over `MemoryStore`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented,
    reason = "test code: panics and dbg output are the failure report"
)]
// Test-only crate: tests fail loudly on bugs instead of threading typed
// errors everywhere (see `Cargo.toml [lints]`).

use axum::body::Body;
use axum::http::{Request, StatusCode};
use serde_json::{Value, json};
use tower::ServiceExt;
use tower_sessions::{MemoryStore, SessionManagerLayer, cookie::SameSite};

use bakawatch_api::routes::account::me::{MeConfig, MeState, router};
use bakawatch_api::session::SESSION_COOKIE_NAME;
use bakawatch_auth::session::{login_session, test_session};
use bakawatch_store::Store;
use bakawatch_store::repos::accounts::RegisterOutcome;
use bakawatch_store::test_helpers::live_store;

fn app(store: Store, sessions: &MemoryStore, allow: bool) -> axum::Router {
    let layer = SessionManagerLayer::new(sessions.clone())
        .with_name(SESSION_COOKIE_NAME)
        .with_http_only(true)
        .with_same_site(SameSite::Lax)
        .with_secure(false);
    axum::Router::new()
        .nest(
            "/api",
            router(MeState::new(
                store,
                MeConfig {
                    allow_anonymous: allow,
                },
            )),
        )
        .layer(layer)
}

async fn get(app: axum::Router, cookie: Option<&str>) -> (StatusCode, Value) {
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

async fn authed_cookie(sessions: &MemoryStore, store: &Store, username: &str) -> String {
    let uid = match store
        .accounts
        .create_account(username, "argon2id-hash")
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

#[tokio::test]
async fn anonymous_inherits_allow_anonymous_true() {
    let sessions = MemoryStore::default();
    let (status, body) = get(app(live_store().await, &sessions, true), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["user"], Value::Null);
    assert_eq!(body["loginMethods"], json!([]));
    assert_eq!(body["canCreateRooms"], json!(true));
    assert_eq!(body["canChooseSlug"], json!(false));
}

#[tokio::test]
async fn anonymous_forbidden_when_disallowed() {
    let sessions = MemoryStore::default();
    let (status, body) = get(app(live_store().await, &sessions, false), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["user"], Value::Null);
    assert_eq!(body["canCreateRooms"], json!(false));
    assert_eq!(body["canChooseSlug"], json!(false));
}

#[tokio::test]
async fn logged_in_user_sees_identity_and_rights() {
    let store = live_store().await;
    let sessions = MemoryStore::default();
    let cookie = authed_cookie(&sessions, &store, "Alice").await;
    for allow in [true, false] {
        let (status, body) = get(app(store.clone(), &sessions, allow), Some(&cookie)).await;
        assert_eq!(status, StatusCode::OK, "allow={allow}");
        assert_eq!(body["user"]["username"], json!("Alice"));
        assert_eq!(body["user"]["siteRole"], json!("user"));
        assert!(body["user"]["id"].as_str().is_some_and(|id| !id.is_empty()));
        assert_eq!(body["loginMethods"], json!(["local"]));
        assert_eq!(body["canCreateRooms"], json!(true));
        assert_eq!(body["canChooseSlug"], json!(true));
    }
}

#[tokio::test]
async fn admin_site_role_flows_into_user_block() {
    let store = live_store().await;
    let sessions = MemoryStore::default();
    let cookie = authed_cookie(&sessions, &store, "Root").await;
    store
        .admin
        .set_site_role(
            &session_uid(&sessions, &cookie).await,
            bakawatch_schema::room::SiteRole::Admin,
        )
        .await
        .unwrap();
    let (status, body) = get(app(store, &sessions, true), Some(&cookie)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["user"]["siteRole"], json!("admin"));
}

async fn session_uid(sessions: &MemoryStore, cookie: &str) -> String {
    use tower_sessions::SessionStore as _;
    let id: tower_sessions::session::Id = cookie
        .split_once('=')
        .expect("name=value cookie")
        .1
        .parse()
        .expect("session id parses");
    let record = sessions.load(&id).await.unwrap().unwrap();
    record.data.get("uid").unwrap().as_str().unwrap().to_owned()
}

#[tokio::test]
async fn disabled_account_treated_as_anonymous() {
    let store = live_store().await;
    let sessions = MemoryStore::default();
    let cookie = authed_cookie(&sessions, &store, "Dave").await;
    let uid = session_uid(&sessions, &cookie).await;
    store.admin.set_disabled(&uid, true).await.unwrap();
    let (status, body) = get(app(store, &sessions, true), Some(&cookie)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["user"], Value::Null);
    assert_eq!(body["loginMethods"], json!([]));
    assert_eq!(body["canCreateRooms"], json!(true));
    assert_eq!(body["canChooseSlug"], json!(false));
}

#[tokio::test]
async fn response_has_exact_shape() {
    let store = live_store().await;
    let sessions = MemoryStore::default();
    let cookie = authed_cookie(&sessions, &store, "Alice").await;
    let (_, body) = get(app(store, &sessions, true), Some(&cookie)).await;
    // The key set is what the contract fixes; the map order is not (serde_json preserve_order).
    let mut top: Vec<&str> = body
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    top.sort_unstable();
    assert_eq!(
        top,
        ["canChooseSlug", "canCreateRooms", "loginMethods", "user"]
    );
    let mut user: Vec<&str> = body["user"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    user.sort_unstable();
    assert_eq!(user, ["displayName", "id", "siteRole", "username"]);
}
