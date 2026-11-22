//! Account password add/change end-to-end (A05):
//! `POST /api/account/password`.
//!
//! HTTP tests run against [`SqlStore`] plus a real
//! `SessionManagerLayer` over [`MemoryStore`]. Sessions are created
//! directly (register + [`login_session`] + save) and passed as cookies,
//! so the OIDC-only case (no password to log in with) is covered too. The
//! ignored live-Valkey test needs a real Valkey:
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
use axum::http::{Request, StatusCode};
use tower::ServiceExt as _;
use tower_sessions::{MemoryStore, SessionManagerLayer, SessionStore, cookie::SameSite};

use bakasync_api::routes::account_routes::{PasswordState, router};
use bakasync_api::routes::auth::AuthConfig;
use bakasync_api::session::layer::SESSION_COOKIE_NAME;
use bakasync_auth::local;
use bakasync_auth::sessions::{login_session, test_session};
use bakasync_domain::accounts::PasswordStore;
use bakasync_domain::accounts::{AccountStore as _, RegisterOutcome, register_account};
use bakasync_store::admin::AdminBackend;
use bakasync_store::sql::SqlStore;
use bakasync_store::test_helpers::{live_sql, live_valkey};

const OLD_PASSWORD: &str = "old-password-xyz";
const NEW_PASSWORD: &str = "brand-new-password-1";

fn config() -> AuthConfig {
    AuthConfig {
        local_auth_enabled: true,
        password_min_length: 12,
    }
}

fn test_app(backend: SqlStore, sessions: &MemoryStore, config: AuthConfig) -> axum::Router {
    let layer = SessionManagerLayer::new(sessions.clone())
        .with_name(SESSION_COOKIE_NAME)
        .with_http_only(true)
        .with_same_site(SameSite::Lax)
        .with_secure(false);
    axum::Router::new()
        .nest(
            "/api",
            router(PasswordState::new(backend, sessions.clone(), config)),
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
    backend: &SqlStore,
    sessions: &MemoryStore,
    username: &str,
    password_hash: &str,
) -> (String, String) {
    logged_in_cookie_for_uid(
        backend,
        sessions,
        &match register_account(backend, username, password_hash)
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
async fn logged_in_cookie_for_uid(
    backend: &SqlStore,
    sessions: &MemoryStore,
    uid: &str,
) -> (String, String) {
    let session = test_session(sessions.clone());
    login_session(&session, uid).await.unwrap();
    session.save().await.unwrap();
    let sid = session.id().expect("cycle_id assigns an id").to_string();
    PasswordStore::track_session(backend, uid, &sid)
        .await
        .unwrap();
    (format!("{SESSION_COOKIE_NAME}={sid}"), uid.to_owned())
}

#[tokio::test]
async fn no_session_gives_401() {
    let valkey = live_valkey().await;
    let backend = live_sql(&valkey.store).await;
    let sessions = MemoryStore::default();
    let (status, body) = post(
        test_app(backend, &sessions, config()),
        serde_json::json!({ "newPassword": NEW_PASSWORD }),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"], serde_json::json!("unauthenticated"));
}

#[tokio::test]
async fn disabled_account_gives_401() {
    let valkey = live_valkey().await;
    let backend = live_sql(&valkey.store).await;
    let sessions = MemoryStore::default();
    let (cookie, uid) = logged_in_cookie(&backend, &sessions, "Dave", "").await;
    AdminBackend::set_disabled(&backend, &uid, true)
        .await
        .unwrap();
    let (status, body) = post(
        test_app(backend, &sessions, config()),
        serde_json::json!({ "newPassword": NEW_PASSWORD }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"], serde_json::json!("unauthenticated"));
}

#[tokio::test]
async fn oidc_only_user_adds_password_without_current() {
    let valkey = live_valkey().await;
    let backend = live_sql(&valkey.store).await;
    let sessions = MemoryStore::default();
    let (cookie, uid) = logged_in_cookie(&backend, &sessions, "Oidc", "").await;
    let (status, body) = post(
        test_app(backend.clone(), &sessions, config()),
        serde_json::json!({ "newPassword": NEW_PASSWORD }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    assert_eq!(body, serde_json::Value::Null);
    let row = backend.load_account(&uid).await.unwrap().unwrap();
    assert!(local::verify_password(NEW_PASSWORD, &row.password_hash));
    assert!(!local::verify_password(OLD_PASSWORD, &row.password_hash));
}

#[tokio::test]
async fn local_user_without_current_gets_400() {
    let valkey = live_valkey().await;
    let backend = live_sql(&valkey.store).await;
    let sessions = MemoryStore::default();
    let old_hash = local::hash_password(OLD_PASSWORD).unwrap();
    let (cookie, uid) = logged_in_cookie(&backend, &sessions, "Carol", &old_hash).await;
    let (status, body) = post(
        test_app(backend.clone(), &sessions, config()),
        serde_json::json!({ "newPassword": NEW_PASSWORD }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        body["error"],
        serde_json::json!("current_password_required")
    );
    let row = backend.load_account(&uid).await.unwrap().unwrap();
    assert_eq!(row.password_hash, old_hash, "hash unchanged");
}

#[tokio::test]
async fn wrong_current_gets_403() {
    let valkey = live_valkey().await;
    let backend = live_sql(&valkey.store).await;
    let sessions = MemoryStore::default();
    let old_hash = local::hash_password(OLD_PASSWORD).unwrap();
    let (cookie, uid) = logged_in_cookie(&backend, &sessions, "Erin", &old_hash).await;
    let (status, body) = post(
        test_app(backend.clone(), &sessions, config()),
        serde_json::json!({ "currentPassword": "not-the-password", "newPassword": NEW_PASSWORD }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"], serde_json::json!("invalid_current_password"));
    let row = backend.load_account(&uid).await.unwrap().unwrap();
    assert!(local::verify_password(OLD_PASSWORD, &row.password_hash));
    assert!(!local::verify_password(NEW_PASSWORD, &row.password_hash));
}

#[tokio::test]
async fn short_new_password_gets_400() {
    let valkey = live_valkey().await;
    let backend = live_sql(&valkey.store).await;
    let sessions = MemoryStore::default();
    let old_hash = local::hash_password(OLD_PASSWORD).unwrap();
    let (cookie, _) = logged_in_cookie(&backend, &sessions, "Frank", &old_hash).await;
    let (status, body) = post(
        test_app(backend, &sessions, config()),
        serde_json::json!({ "currentPassword": OLD_PASSWORD, "newPassword": "short" }),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], serde_json::json!("password_too_short"));
}

#[tokio::test]
async fn configured_minimum_below_floor_still_enforces_8() {
    let valkey = live_valkey().await;
    let backend = live_sql(&valkey.store).await;
    let sessions = MemoryStore::default();
    let old_hash = local::hash_password(OLD_PASSWORD).unwrap();
    let (cookie, _) = logged_in_cookie(&backend, &sessions, "Gail", &old_hash).await;
    let low = AuthConfig {
        local_auth_enabled: true,
        password_min_length: 3,
    };
    // 7 chars: passes the configured 3 but not the floor of 8.
    let (status, body) = post(
        test_app(backend, &sessions, low),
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

    let valkey = live_valkey().await;
    let backend = live_sql(&valkey.store).await;
    let sessions = MemoryStore::default();
    let old_hash = local::hash_password(OLD_PASSWORD).unwrap();
    let uid = match register_account(&backend, "Heidi", &old_hash)
        .await
        .unwrap()
    {
        RegisterOutcome::Created { uid } => uid,
        RegisterOutcome::NameTaken => panic!("fresh name taken"),
    };
    let (current_cookie, _) = logged_in_cookie_for_uid(&backend, &sessions, &uid).await;
    let (other_cookie_a, _) = logged_in_cookie_for_uid(&backend, &sessions, &uid).await;
    let (other_cookie_b, _) = logged_in_cookie_for_uid(&backend, &sessions, &uid).await;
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
        test_app(backend.clone(), &sessions, config()),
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
        PasswordStore::live_session_ids(&backend, &uid)
            .await
            .unwrap(),
        [current_sid.to_string()]
    );

    // The new hash verifies and the old one does not.
    let row = backend.load_account(&uid).await.unwrap().unwrap();
    assert!(local::verify_password(NEW_PASSWORD, &row.password_hash));
    assert!(!local::verify_password(OLD_PASSWORD, &row.password_hash));

    // The surviving session still authenticates (index + record agree).
    let (status, _) = post(
        test_app(backend.clone(), &sessions, config()),
        serde_json::json!({ "currentPassword": NEW_PASSWORD, "newPassword": "another-new-pw-2" }),
        Some(&current_cookie),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let row = backend.load_account(&uid).await.unwrap().unwrap();
    assert!(local::verify_password(
        "another-new-pw-2",
        &row.password_hash
    ));
}

/// Revocation against live Valkey + SQL, including the `user:{uid}:sessions`
/// index writes in `ValkeySessionStore::save`. Ignored by default; run with
/// `VALKEY_TEST_URL=redis://127.0.0.1:<free port> cargo test -- --ignored`.
#[tokio::test]
async fn live_valkey_revoke_keeps_current_session() {
    use bakasync_api::session::layer::session_layer;
    use bakasync_auth::session_store::ValkeySessionStore;
    use bakasync_domain::accounts::AccountRepo as _;

    let store = bakasync_store::test_helpers::connect_test_store()
        .await
        .expect("connect to Valkey");
    let dir = tempfile::tempdir().expect("tempdir");
    let db_url =
        bakasync_store::test_helpers::sqlite_test_url(&dir.path().join("account-password.db"));
    // Accounts live in SQL like production (fresh temp database per run);
    // sessions and the session index stay on live Valkey.
    let meta = bakasync_store::test_helpers::connect_sql(&db_url, store.clone())
        .await
        .expect("connect to SQL metadata");
    let sessions = ValkeySessionStore::new(store.clone());
    let app = axum::Router::new()
        .nest(
            "/api",
            router(PasswordState::new(meta.clone(), sessions, config())),
        )
        .layer(session_layer(&store, Some("sync.example.com")));

    // OIDC-only row: empty hash, no local login possible.
    let uid = match meta.create_account("a05live", "x").await.expect("create") {
        RegisterOutcome::Created { uid } => uid,
        RegisterOutcome::NameTaken => panic!("fresh name taken"),
    };
    PasswordStore::set_password_hash(&meta, &uid, "")
        .await
        .expect("clear hash");
    let index_key = bakasync_store::valkey::keys::user_sessions(&uid);

    // Two sessions through the real store: save() also writes the index.
    let sessions_handle = ValkeySessionStore::new(store.clone());
    let mut sids = Vec::new();
    for _ in 0..2 {
        let session = test_session(sessions_handle.clone());
        login_session(&session, &uid).await.unwrap();
        session.save().await.unwrap();
        sids.push(session.id().expect("cycle_id assigns an id").to_string());
    }
    let members: Vec<String> = store.smembers(&index_key).await.unwrap();
    assert_eq!(members.len(), 2, "save() tracks both sessions");

    // Password add from the first session revokes the second.
    let (status, _) = post(
        app,
        serde_json::json!({ "newPassword": NEW_PASSWORD }),
        Some(&format!("{SESSION_COOKIE_NAME}={}", sids[0])),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let gone: Option<String> = store.get(&format!("session:{}", sids[1])).await.unwrap();
    assert_eq!(gone, None, "other session record deleted");
    let kept: Option<String> = store.get(&format!("session:{}", sids[0])).await.unwrap();
    assert!(kept.is_some(), "current session record kept");
    let members: Vec<String> = store.smembers(&index_key).await.unwrap();
    assert_eq!(members, [sids[0].clone()]);
    let hash = meta
        .password_hash(&uid)
        .await
        .expect("read hash")
        .expect("row exists");
    assert!(local::verify_password(NEW_PASSWORD, &hash));

    // Cleanup: both session records, the index, and the SQL account (the
    // temp database goes with the dir).
    for sid in &sids {
        store.del(&format!("session:{sid}")).await.unwrap();
    }
    store.del(&index_key).await.unwrap();
    meta.delete_account(&uid).await.expect("cleanup account");
}
