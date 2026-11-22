//! `GET /api/me` through the public router (mirrors the former
//! `src/routes/me.rs` handler unit tests, now driven via `oneshot` with a
//! real `SessionManagerLayer` over `MemoryStore`).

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
use tower::ServiceExt;
use tower_sessions::{MemoryStore, SessionManagerLayer, cookie::SameSite};

use bakasync_api::routes::me::{MeConfig, MeState, router};
use bakasync_api::session::layer::SESSION_COOKIE_NAME;
use bakasync_auth::sessions::{login_session, test_session};
use bakasync_domain::accounts::AccountRepo;
use bakasync_domain::accounts::{RegisterOutcome, register_account};
use bakasync_store::admin::AdminBackend;
use bakasync_store::sql::SqlStore;
use bakasync_store::test_helpers::{live_sql, live_valkey};

fn app(store: SqlStore, sessions: &MemoryStore, allow: bool) -> axum::Router {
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

async fn authed_cookie(sessions: &MemoryStore, store: &SqlStore, username: &str) -> String {
    let uid = match register_account(store, username, "argon2id-hash")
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
    let valkey = live_valkey().await;
    let sessions = MemoryStore::default();
    let (status, body) = get(app(live_sql(&valkey.store).await, &sessions, true), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["user"], Value::Null);
    assert_eq!(body["loginMethods"], json!([]));
    assert_eq!(body["canCreateRooms"], json!(true));
    assert_eq!(body["canChooseSlug"], json!(false));
}

#[tokio::test]
async fn anonymous_forbidden_when_disallowed() {
    let valkey = live_valkey().await;
    let sessions = MemoryStore::default();
    let (status, body) = get(app(live_sql(&valkey.store).await, &sessions, false), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["user"], Value::Null);
    assert_eq!(body["canCreateRooms"], json!(false));
    assert_eq!(body["canChooseSlug"], json!(false));
}

#[tokio::test]
async fn logged_in_user_sees_identity_and_rights() {
    let valkey = live_valkey().await;
    let store = live_sql(&valkey.store).await;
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
    let valkey = live_valkey().await;
    let store = live_sql(&valkey.store).await;
    let sessions = MemoryStore::default();
    let cookie = authed_cookie(&sessions, &store, "Root").await;
    AdminBackend::set_site_role(&store, &session_uid(&sessions, &cookie).await, "admin")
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

/// A store that always fails, to prove the route fails closed with 500
/// through the public router (both the session-lookup and the
/// identities-lookup error paths).
#[derive(Clone, Copy)]
enum FailMode {
    SessionLookup,
    Identities,
}

#[derive(Clone, Copy)]
struct FailStore(FailMode);

#[allow(clippy::unused_async_trait_impl)] // failing fake of an async store trait; nothing to await.
impl bakasync_domain::accounts::AccountStore for FailStore {
    type Error = String;

    async fn claim_account(
        &self,
        _new: bakasync_domain::accounts::NewAccount<'_>,
    ) -> Result<bakasync_domain::accounts::ClaimOutcome, String> {
        Err("down".to_owned())
    }

    async fn lookup_uid(&self, _name_key: &str) -> Result<Option<String>, String> {
        Err("down".to_owned())
    }

    async fn load_account(
        &self,
        uid: &str,
    ) -> Result<Option<bakasync_domain::accounts::StoredAccount>, String> {
        match self.0 {
            FailMode::SessionLookup => Err("down".to_owned()),
            FailMode::Identities => Ok(Some(bakasync_domain::accounts::StoredAccount {
                uid: uid.to_owned(),
                username: "Zed".to_owned(),
                display_name: None,
                password_hash: "hash".to_owned(),
                site_role: "user".to_owned(),
                disabled: false,
                created_at: "1".to_owned(),
            })),
        }
    }
}

#[allow(clippy::unused_async_trait_impl)] // failing fake of an async store trait; nothing to await.
impl bakasync_domain::identities::OidcStore for FailStore {
    async fn lookup_identity(&self, _provider: &str, _sub: &str) -> Result<Option<String>, String> {
        Err("down".to_owned())
    }

    async fn claim_oidc_account(
        &self,
        _new: bakasync_domain::identities::NewOidcAccount<'_>,
    ) -> Result<bakasync_domain::identities::ClaimOidcOutcome, String> {
        Err("down".to_owned())
    }

    async fn load_identities(&self, _uid: &str) -> Result<Vec<String>, String> {
        Err("down".to_owned())
    }
}

/// Repository over the same failing backend: the session-lookup
/// path fails closed through the repository trait.
#[allow(clippy::unused_async_trait_impl)] // failing fake of an async store trait; nothing to await.
impl AccountRepo for FailStore {
    type Error = String;

    async fn create_account(
        &self,
        _username: &str,
        _password_hash: &str,
    ) -> Result<bakasync_domain::accounts::RegisterOutcome, String> {
        Err("down".to_owned())
    }

    async fn find_by_username(
        &self,
        _username: &str,
    ) -> Result<Option<bakasync_domain::accounts::StoredAccount>, String> {
        Err("down".to_owned())
    }

    async fn find_by_uid(
        &self,
        uid: &str,
    ) -> Result<Option<bakasync_domain::accounts::StoredAccount>, String> {
        match self.0 {
            FailMode::SessionLookup => Err("down".to_owned()),
            FailMode::Identities => Ok(Some(bakasync_domain::accounts::StoredAccount {
                uid: uid.to_owned(),
                username: "Zed".to_owned(),
                display_name: None,
                password_hash: "hash".to_owned(),
                site_role: "user".to_owned(),
                disabled: false,
                created_at: "1".to_owned(),
            })),
        }
    }

    async fn set_disabled(&self, _uid: &str, _disabled: bool) -> Result<(), String> {
        Err("down".to_owned())
    }

    async fn password_hash(&self, _uid: &str) -> Result<Option<String>, String> {
        Err("down".to_owned())
    }

    async fn set_password_hash(&self, _uid: &str, _hash: &str) -> Result<(), String> {
        Err("down".to_owned())
    }

    async fn set_display_name(&self, _uid: &str, _name: Option<&str>) -> Result<(), String> {
        Err("down".to_owned())
    }

    async fn delete_account(&self, _uid: &str) -> Result<bool, String> {
        Err("down".to_owned())
    }
}

fn fail_app(sessions: &MemoryStore, mode: FailMode) -> axum::Router {
    let layer = SessionManagerLayer::new(sessions.clone())
        .with_name(SESSION_COOKIE_NAME)
        .with_http_only(true)
        .with_same_site(SameSite::Lax)
        .with_secure(false);
    axum::Router::new()
        .nest(
            "/api",
            router(MeState::new(
                FailStore(mode),
                MeConfig {
                    allow_anonymous: true,
                },
            )),
        )
        .layer(layer)
}

async fn uid_cookie(sessions: &MemoryStore) -> String {
    let session = test_session(sessions.clone());
    login_session(&session, "uid-1").await.unwrap();
    session.save().await.unwrap();
    format!("{SESSION_COOKIE_NAME}={}", session.id().expect("id"))
}

#[tokio::test]
async fn backend_failure_on_session_lookup_is_500() {
    let sessions = MemoryStore::default();
    let cookie = uid_cookie(&sessions).await;
    let (status, body) = get(fail_app(&sessions, FailMode::SessionLookup), Some(&cookie)).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(body["error"], json!("internal_error"));
}

#[tokio::test]
async fn backend_failure_on_identities_lookup_is_500() {
    let sessions = MemoryStore::default();
    let cookie = uid_cookie(&sessions).await;
    let (status, body) = get(fail_app(&sessions, FailMode::Identities), Some(&cookie)).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(body["error"], json!("internal_error"));
}

#[tokio::test]
async fn disabled_account_treated_as_anonymous() {
    let valkey = live_valkey().await;
    let store = live_sql(&valkey.store).await;
    let sessions = MemoryStore::default();
    let cookie = authed_cookie(&sessions, &store, "Dave").await;
    let uid = session_uid(&sessions, &cookie).await;
    AdminBackend::set_disabled(&store, &uid, true)
        .await
        .unwrap();
    let (status, body) = get(app(store, &sessions, true), Some(&cookie)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["user"], Value::Null);
    assert_eq!(body["loginMethods"], json!([]));
    assert_eq!(body["canCreateRooms"], json!(true));
    assert_eq!(body["canChooseSlug"], json!(false));
}

#[tokio::test]
async fn response_has_exact_shape() {
    let valkey = live_valkey().await;
    let store = live_sql(&valkey.store).await;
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
