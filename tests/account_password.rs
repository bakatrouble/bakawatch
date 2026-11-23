//! Account password add/change end-to-end (A05):
//! `POST /api/account/password`.
//!
//! HTTP tests run against the live [`Store`] plus a real
//! `SessionManagerLayer` over the store's session backend. Sessions are
//! created directly (register + [`login_session`] + save) and passed as
//! cookies, so the OIDC-only case (no password to log in with) is covered
//! too.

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
use tower_sessions::{SessionManagerLayer, SessionStore, cookie::SameSite};

use bakawatch_api::routes::account_routes::{PasswordState, router};
use bakawatch_api::routes::auth::AuthConfig;
use bakawatch_api::session::layer::SESSION_COOKIE_NAME;
use bakawatch_auth::local;
use bakawatch_auth::session_store::ValkeySessionStore;
use bakawatch_auth::sessions::{login_session, test_session};
use bakawatch_store::Store;
use bakawatch_store::accounts::PasswordStore;
use bakawatch_store::accounts::{AccountStore, RegisterOutcome, register_account};
use bakawatch_store::admin::AdminBackend;
use bakawatch_store::test_helpers::live_store;

const OLD_PASSWORD: &str = "old-password-xyz";
const NEW_PASSWORD: &str = "brand-new-password-1";

fn config() -> AuthConfig {
    AuthConfig {
        local_auth_enabled: true,
        password_min_length: 12,
    }
}

fn test_app(backend: Store, config: AuthConfig) -> axum::Router {
    let sessions = ValkeySessionStore::new(backend.sessions.clone());
    let layer = SessionManagerLayer::new(sessions.clone())
        .with_name(SESSION_COOKIE_NAME)
        .with_http_only(true)
        .with_same_site(SameSite::Lax)
        .with_secure(false);
    axum::Router::new()
        .nest(
            "/api",
            router(PasswordState::new(backend, sessions, config)),
        )
        .layer(layer)
}

async fn post(
    app: axum::Router,
    body: serde_json::Value,
    cookie: Option<&str>,
) -> (StatusCode, serde_json::Value) {
    let mut builder = Request::builder()
        .method("POST")
        .uri("/api/account/password")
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
        serde_json::Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    (status, json)
}

/// Register `username` with `password_hash` (empty for OIDC-only) and
/// return a saved, tracked session cookie plus the uid.
async fn logged_in_cookie(
    backend: &Store,
    username: &str,
    password_hash: &str,
) -> (String, String) {
    logged_in_cookie_for_uid(
        backend,
        &match register_account(&backend.accounts, username, password_hash)
            .await
            .unwrap()
        {
            RegisterOutcome::Created { uid } => uid,
            RegisterOutcome::NameTaken => panic!("fresh name taken"),
        },
    )
    .await
}

/// A saved, tracked session cookie for an existing uid.
async fn logged_in_cookie_for_uid(backend: &Store, uid: &str) -> (String, String) {
    let session = test_session(ValkeySessionStore::new(backend.sessions.clone()));
    login_session(&session, uid).await.unwrap();
    session.save().await.unwrap();
    let sid = session.id().expect("cycle_id assigns an id").to_string();
    PasswordStore::track_session(&backend.accounts, uid, &sid)
        .await
        .unwrap();
    (format!("{SESSION_COOKIE_NAME}={sid}"), uid.to_owned())
}

#[tokio::test]
async fn no_session_gives_401() {
    let backend = live_store().await;
    let (status, body) = post(
        test_app(backend, config()),
        serde_json::json!({ "newPassword": NEW_PASSWORD }),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"], serde_json::json!("unauthenticated"));
}

#[tokio::test]
async fn disabled_account_gives_401() {
    let backend = live_store().await;
    let (cookie, uid) = logged_in_cookie(&backend, "Dave", "").await;
    AdminBackend::set_disabled(&backend.admin, &uid, true)
        .await
        .unwrap();
    let (status, body) = post(
        test_app(backend, config()),
        serde_json::json!({ "newPassword": NEW_PASSWORD }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"], serde_json::json!("unauthenticated"));
}

#[tokio::test]
async fn oidc_only_user_adds_password_without_current() {
    let backend = live_store().await;
    let (cookie, uid) = logged_in_cookie(&backend, "Oidc", "").await;
    let (status, body) = post(
        test_app(backend.clone(), config()),
        serde_json::json!({ "newPassword": NEW_PASSWORD }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    assert_eq!(body, serde_json::Value::Null);
    let row = AccountStore::load_account(&backend.accounts, &uid)
        .await
        .unwrap()
        .unwrap();
    assert!(local::verify_password(NEW_PASSWORD, &row.password_hash));
    assert!(!local::verify_password(OLD_PASSWORD, &row.password_hash));
}

#[tokio::test]
async fn local_user_without_current_gets_400() {
    let backend = live_store().await;
    let old_hash = local::hash_password(OLD_PASSWORD).unwrap();
    let (cookie, uid) = logged_in_cookie(&backend, "Carol", &old_hash).await;
    let (status, body) = post(
        test_app(backend.clone(), config()),
        serde_json::json!({ "newPassword": NEW_PASSWORD }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        body["error"],
        serde_json::json!("current_password_required")
    );
    let row = AccountStore::load_account(&backend.accounts, &uid)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(row.password_hash, old_hash, "hash unchanged");
}

#[tokio::test]
async fn wrong_current_gets_403() {
    let backend = live_store().await;
    let old_hash = local::hash_password(OLD_PASSWORD).unwrap();
    let (cookie, uid) = logged_in_cookie(&backend, "Erin", &old_hash).await;
    let (status, body) = post(
        test_app(backend.clone(), config()),
        serde_json::json!({ "currentPassword": "not-the-password", "newPassword": NEW_PASSWORD }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"], serde_json::json!("invalid_current_password"));
    let row = AccountStore::load_account(&backend.accounts, &uid)
        .await
        .unwrap()
        .unwrap();
    assert!(local::verify_password(OLD_PASSWORD, &row.password_hash));
    assert!(!local::verify_password(NEW_PASSWORD, &row.password_hash));
}

#[tokio::test]
async fn short_new_password_gets_400() {
    let backend = live_store().await;
    let old_hash = local::hash_password(OLD_PASSWORD).unwrap();
    let (cookie, _) = logged_in_cookie(&backend, "Frank", &old_hash).await;
    let (status, body) = post(
        test_app(backend, config()),
        serde_json::json!({ "currentPassword": OLD_PASSWORD, "newPassword": "short" }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], serde_json::json!("password_too_short"));
}

#[tokio::test]
async fn configured_minimum_below_floor_still_enforces_8() {
    let backend = live_store().await;
    let old_hash = local::hash_password(OLD_PASSWORD).unwrap();
    let (cookie, _) = logged_in_cookie(&backend, "Gail", &old_hash).await;
    let low = AuthConfig {
        local_auth_enabled: true,
        password_min_length: 3,
    };
    // 7 chars: passes the configured 3 but not the floor of 8.
    let (status, body) = post(
        test_app(backend, low),
        serde_json::json!({ "currentPassword": OLD_PASSWORD, "newPassword": "1234567" }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], serde_json::json!("password_too_short"));
}

#[tokio::test]
async fn success_revokes_other_sessions_and_keeps_current() {
    use tower_sessions::session::Id;

    let backend = live_store().await;
    let sessions = ValkeySessionStore::new(backend.sessions.clone());
    let old_hash = local::hash_password(OLD_PASSWORD).unwrap();
    let uid = match register_account(&backend.accounts, "Heidi", &old_hash)
        .await
        .unwrap()
    {
        RegisterOutcome::Created { uid } => uid,
        RegisterOutcome::NameTaken => panic!("fresh name taken"),
    };
    let (current_cookie, _) = logged_in_cookie_for_uid(&backend, &uid).await;
    let (other_cookie_a, _) = logged_in_cookie_for_uid(&backend, &uid).await;
    let (other_cookie_b, _) = logged_in_cookie_for_uid(&backend, &uid).await;
    let sid_of = |cookie: &str| {
        cookie
            .split_once('=')
            .expect("name=value cookie")
            .1
            .parse::<Id>()
            .expect("session id parses")
    };
    let current_sid = sid_of(&current_cookie);

    let (status, _) = post(
        test_app(backend.clone(), config()),
        serde_json::json!({ "currentPassword": OLD_PASSWORD, "newPassword": NEW_PASSWORD }),
        Some(&current_cookie),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    // Other records are gone from the session store; the current one
    // survives, and the index holds only it.
    assert!(sessions.load(&current_sid).await.unwrap().is_some());
    for cookie in [&other_cookie_a, &other_cookie_b] {
        let sid = sid_of(cookie);
        assert!(
            sessions.load(&sid).await.unwrap().is_none(),
            "revoked: {sid}"
        );
    }
    assert_eq!(
        PasswordStore::live_session_ids(&backend.accounts, &uid)
            .await
            .unwrap(),
        [current_sid.to_string()]
    );

    // The new hash verifies and the old one does not.
    let row = AccountStore::load_account(&backend.accounts, &uid)
        .await
        .unwrap()
        .unwrap();
    assert!(local::verify_password(NEW_PASSWORD, &row.password_hash));
    assert!(!local::verify_password(OLD_PASSWORD, &row.password_hash));

    // The surviving session still authenticates (index + record agree).
    let (status, _) = post(
        test_app(backend.clone(), config()),
        serde_json::json!({ "currentPassword": NEW_PASSWORD, "newPassword": "another-new-pw-2" }),
        Some(&current_cookie),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let row = AccountStore::load_account(&backend.accounts, &uid)
        .await
        .unwrap()
        .unwrap();
    assert!(local::verify_password(
        "another-new-pw-2",
        &row.password_hash
    ));
}

/// Revocation against the live store, including the session-index writes
/// in `ValkeySessionStore::save`.
#[tokio::test]
async fn live_valkey_revoke_keeps_current_session() {
    use bakawatch_api::session::layer::session_layer;
    use bakawatch_store::accounts::AccountRepo;

    let store = live_store().await;
    let sessions = ValkeySessionStore::new(store.sessions.clone());
    let app = axum::Router::new()
        .nest(
            "/api",
            router(PasswordState::new(store.clone(), sessions, config())),
        )
        .layer(session_layer(&store.sessions, Some("sync.example.com")));

    // OIDC-only row: empty hash, no local login possible.
    let uid = match store
        .accounts
        .create_account("a05live", "x")
        .await
        .expect("create")
    {
        RegisterOutcome::Created { uid } => uid,
        RegisterOutcome::NameTaken => panic!("fresh name taken"),
    };
    PasswordStore::set_password_hash(&store.accounts, &uid, "")
        .await
        .expect("clear hash");

    // Two sessions through the real store: save() also writes the index.
    let sessions_handle = ValkeySessionStore::new(store.sessions.clone());
    let mut sids = Vec::new();
    for _ in 0..2 {
        let session = test_session(sessions_handle.clone());
        login_session(&session, &uid).await.unwrap();
        session.save().await.unwrap();
        sids.push(session.id().expect("cycle_id assigns an id").to_string());
    }
    let members = PasswordStore::live_session_ids(&store.accounts, &uid)
        .await
        .expect("index reads");
    assert_eq!(members.len(), 2, "save() tracks both sessions");

    // Password add from the first session revokes the second.
    let (status, _) = post(
        app,
        serde_json::json!({ "newPassword": NEW_PASSWORD }),
        Some(&format!("{SESSION_COOKIE_NAME}={}", sids[0])),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let sid = |raw: &str| {
        raw.parse::<tower_sessions::session::Id>()
            .expect("session id parses")
    };
    let gone = sessions_handle.load(&sid(&sids[1])).await.expect("load");
    assert!(gone.is_none(), "other session record deleted");
    let kept = sessions_handle.load(&sid(&sids[0])).await.expect("load");
    assert!(kept.is_some(), "current session record kept");
    let members = PasswordStore::live_session_ids(&store.accounts, &uid)
        .await
        .expect("index reads");
    assert_eq!(members, [sids[0].clone()]);
    let hash = AccountRepo::password_hash(&store.accounts, &uid)
        .await
        .expect("read hash")
        .expect("row exists");
    assert!(local::verify_password(NEW_PASSWORD, &hash));
}
