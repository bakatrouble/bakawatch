//! Admin user management end-to-end (A07):
//! `GET /api/admin/users`, `PATCH /api/admin/users/{uid}`.
//!
//! HTTP tests run against a wrapper around [`KevyStore`] (account
//! rows plus a recorded audit list) and a real `SessionManagerLayer` over
//! [`MemoryStore`]. Sessions are created directly (register +
//! [`login_session`] + save) and passed as cookies. Login refusal for a
//! disabled account calls the shared A01 [`login`] handler directly. The
//! ignored live-Valkey test needs a real Valkey:
//! `VALKEY_TEST_URL=redis://127.0.0.1:<free port>` (then `docker stop <id>`).

use std::sync::{Arc, Mutex};

use axum::Json;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use tower::ServiceExt as _;
use tower_sessions::{MemoryStore, SessionManagerLayer, SessionStore as _, cookie::SameSite};

mod support;

use bakasync::auth::account_routes::PasswordStore;
use bakasync::auth::accounts::{AccountStore, RegisterOutcome, StoredAccount, register_account};
use bakasync::auth::oidc_identity::{ClaimOidcOutcome, NewOidcAccount, OidcStore};
use bakasync::auth::routes::{AuthConfig, AuthState, ClientIp, LoginRequest, login};
use bakasync::auth::sessions::{SESSION_COOKIE_NAME, login_session, test_session};
use bakasync::routes::admin::{AdminState, router};
use bakasync::routes::admin_store::AdminBackend;
use support::kevy_store::KevyStore;

/// Fake admin backend: [`KevyStore`] rows, a recorded `audit:admin`
/// list, and the uid registry the list endpoint paginates over. Clone shares
/// all three. The uid registry is filled by [`Backend::register`], which is
/// the only way tests create users, so the list is complete.
#[derive(Debug, Clone, Default)]
struct Backend {
    accounts: KevyStore,
    uids: Arc<Mutex<Vec<String>>>,
    audit: Arc<Mutex<Vec<String>>>,
}

impl Backend {
    /// Register `username` and remember the uid for listing.
    async fn register(&self, username: &str, password_hash: &str) -> String {
        let uid = match register_account(&self.accounts, username, password_hash)
            .await
            .unwrap()
        {
            RegisterOutcome::Created { uid } => uid,
            RegisterOutcome::NameTaken => panic!("fresh name taken: {username}"),
        };
        self.uids.lock().unwrap().push(uid.clone());
        uid
    }

    /// Raw audit entries appended so far, in order.
    fn audit_entries(&self) -> Vec<String> {
        self.audit.lock().unwrap().clone()
    }
}

impl AccountStore for Backend {
    type Error = String;

    async fn claim_account(
        &self,
        new: bakasync::auth::accounts::NewAccount<'_>,
    ) -> Result<bakasync::auth::accounts::ClaimOutcome, Self::Error> {
        self.accounts.claim_account(new).await
    }

    async fn lookup_uid(&self, name_key: &str) -> Result<Option<String>, Self::Error> {
        self.accounts.lookup_uid(name_key).await
    }

    async fn load_account(&self, uid: &str) -> Result<Option<StoredAccount>, Self::Error> {
        self.accounts.load_account(uid).await
    }
}

impl OidcStore for Backend {
    async fn lookup_identity(
        &self,
        provider: &str,
        sub: &str,
    ) -> Result<Option<String>, Self::Error> {
        self.accounts.lookup_identity(provider, sub).await
    }

    async fn claim_oidc_account(
        &self,
        new: NewOidcAccount<'_>,
    ) -> Result<ClaimOidcOutcome, Self::Error> {
        let outcome = self.accounts.claim_oidc_account(new).await?;
        if outcome == ClaimOidcOutcome::Created {
            self.uids.lock().unwrap().push(new.uid.to_owned());
        }
        Ok(outcome)
    }

    async fn load_identities(&self, uid: &str) -> Result<Vec<String>, Self::Error> {
        self.accounts.load_identities(uid).await
    }
}

impl AdminBackend for Backend {
    async fn list_accounts(&self) -> Result<Vec<StoredAccount>, Self::Error> {
        let uids: Vec<String> = self.uids.lock().unwrap().clone();
        let mut rows = Vec::new();
        for uid in &uids {
            if let Some(row) = self.accounts.load_account(uid).await? {
                rows.push(row);
            }
        }
        rows.sort_by(|a, b| {
            a.username
                .to_lowercase()
                .cmp(&b.username.to_lowercase())
                .then(a.uid.cmp(&b.uid))
        });
        Ok(rows)
    }

    async fn set_site_role(&self, uid: &str, role: &str) -> Result<(), Self::Error> {
        AdminBackend::set_site_role(&self.accounts, uid, role).await
    }

    async fn set_disabled(&self, uid: &str, disabled: bool) -> Result<(), Self::Error> {
        AdminBackend::set_disabled(&self.accounts, uid, disabled).await
    }

    async fn live_session_ids(&self, uid: &str) -> Result<Vec<String>, Self::Error> {
        PasswordStore::live_session_ids(&self.accounts, uid).await
    }

    async fn forget_session(&self, uid: &str, sid: &str) -> Result<(), Self::Error> {
        PasswordStore::forget_session(&self.accounts, uid, sid).await
    }

    async fn list_room_states(&self) -> Result<Vec<bakasync::realtime::RoomState>, Self::Error> {
        Ok(Vec::new())
    }

    async fn append_audit(&self, entry_json: &str) -> Result<(), Self::Error> {
        self.audit.lock().unwrap().push(entry_json.to_owned());
        Ok(())
    }
}

fn test_app(backend: Backend, sessions: &MemoryStore) -> axum::Router {
    let layer = SessionManagerLayer::new(sessions.clone())
        .with_name(SESSION_COOKIE_NAME)
        .with_http_only(true)
        .with_same_site(SameSite::Lax)
        .with_secure(false);
    router(AdminState::new(backend, sessions.clone())).layer(layer)
}

async fn request(
    app: axum::Router,
    method: &str,
    uri: &str,
    body: Option<serde_json::Value>,
    cookie: Option<&str>,
) -> (StatusCode, serde_json::Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    if body.is_some() {
        builder = builder.header("content-type", "application/json");
    }
    if let Some(cookie) = cookie {
        builder = builder.header("cookie", cookie);
    }
    let body = match body {
        Some(json) => Body::from(json.to_string()),
        None => Body::empty(),
    };
    let response = app.oneshot(builder.body(body).unwrap()).await.unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 256 * 1024)
        .await
        .unwrap();
    let json = if bytes.is_empty() {
        serde_json::Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    (status, json)
}

/// A saved, tracked session cookie for an existing uid.
async fn cookie_for(backend: &Backend, sessions: &MemoryStore, uid: &str) -> (String, String) {
    let session = test_session(sessions.clone());
    login_session(&session, uid).await.unwrap();
    session.save().await.unwrap();
    let sid = session.id().expect("cycle_id assigns an id").to_string();
    PasswordStore::track_session(&backend.accounts, uid, &sid)
        .await
        .unwrap();
    (format!("{SESSION_COOKIE_NAME}={sid}"), sid)
}

/// Register `username` (local) and return a tracked session cookie + uid.
async fn logged_in(
    backend: &Backend,
    sessions: &MemoryStore,
    username: &str,
) -> (String, String, String) {
    let uid = backend.register(username, "argon2id-hash").await;
    let (cookie, sid) = cookie_for(backend, sessions, &uid).await;
    (cookie, sid, uid)
}

/// An admin account with a tracked session cookie.
async fn admin(backend: &Backend, sessions: &MemoryStore, username: &str) -> (String, String) {
    let (_, _, uid) = logged_in(backend, sessions, username).await;
    AdminBackend::set_site_role(&backend.accounts, &uid, "admin")
        .await
        .unwrap();
    let (cookie, _) = cookie_for(backend, sessions, &uid).await;
    (cookie, uid)
}

#[tokio::test]
async fn no_session_get_is_401() {
    let backend = Backend::default();
    let sessions = MemoryStore::default();
    backend.register("Alice", "hash").await;
    let (status, body) = request(
        test_app(backend, &sessions),
        "GET",
        "/api/admin/users",
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"], serde_json::json!("unauthenticated"));
}

#[tokio::test]
async fn non_admin_get_is_403() {
    let backend = Backend::default();
    let sessions = MemoryStore::default();
    let (cookie, _, _) = logged_in(&backend, &sessions, "Alice").await;
    let (status, body) = request(
        test_app(backend, &sessions),
        "GET",
        "/api/admin/users",
        None,
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"], serde_json::json!("forbidden"));
}

#[tokio::test]
async fn non_admin_patch_is_403() {
    let backend = Backend::default();
    let sessions = MemoryStore::default();
    let (cookie, _, _) = logged_in(&backend, &sessions, "Alice").await;
    let target = backend.register("Bob", "hash").await;
    let (status, body) = request(
        test_app(backend, &sessions),
        "PATCH",
        &format!("/api/admin/users/{target}"),
        Some(serde_json::json!({ "siteRole": "admin" })),
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"], serde_json::json!("forbidden"));
}

#[tokio::test]
async fn no_session_patch_is_401() {
    let backend = Backend::default();
    let sessions = MemoryStore::default();
    let target = backend.register("Bob", "hash").await;
    let (status, body) = request(
        test_app(backend, &sessions),
        "PATCH",
        &format!("/api/admin/users/{target}"),
        Some(serde_json::json!({ "disabled": true })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"], serde_json::json!("unauthenticated"));
}

#[tokio::test]
async fn list_returns_sorted_rows_with_login_methods() {
    let backend = Backend::default();
    let sessions = MemoryStore::default();
    backend.register("Zara", "argon2id-hash").await;
    backend.register("amy", "argon2id-hash").await;
    backend.register("Mike", "").await;
    let (admin_cookie, _) = admin(&backend, &sessions, "Root").await;
    let (status, body) = request(
        test_app(backend.clone(), &sessions),
        "GET",
        "/api/admin/users",
        None,
        Some(&admin_cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let names: Vec<&str> = body
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["username"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["amy", "Mike", "Root", "Zara"]);
    for row in body.as_array().unwrap() {
        for key in [
            "createdAt",
            "disabled",
            "id",
            "loginMethods",
            "siteRole",
            "username",
        ] {
            assert!(row.get(key).is_some(), "missing {key} in {row}");
        }
    }
    let amy = &body[0];
    assert_eq!(amy["loginMethods"], serde_json::json!(["local"]));
    assert_eq!(amy["siteRole"], serde_json::json!("user"));
    assert_eq!(amy["disabled"], serde_json::json!(false));
    let mike = &body[1];
    assert_eq!(mike["loginMethods"], serde_json::json!([]));
    let root = &body[2];
    assert_eq!(root["siteRole"], serde_json::json!("admin"));
}

#[tokio::test]
async fn list_paginates_with_limit_and_offset() {
    let backend = Backend::default();
    let sessions = MemoryStore::default();
    for name in ["ann", "bob", "cat", "dan", "eve"] {
        backend.register(name, "hash").await;
    }
    let (admin_cookie, _) = admin(&backend, &sessions, "Root").await;
    let (status, body) = request(
        test_app(backend.clone(), &sessions),
        "GET",
        "/api/admin/users?limit=2&offset=1",
        None,
        Some(&admin_cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let names: Vec<&str> = body
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["username"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["bob", "cat"]);
    // Past the end is an empty list, not an error.
    let (status, body) = request(
        test_app(backend, &sessions),
        "GET",
        "/api/admin/users?limit=2&offset=99",
        None,
        Some(&admin_cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body, serde_json::json!([]));
}

#[tokio::test]
async fn promote_and_demote_roundtrip_with_audit() {
    let backend = Backend::default();
    let sessions = MemoryStore::default();
    let target = backend.register("Bob", "hash").await;
    let (admin_cookie, admin_uid) = admin(&backend, &sessions, "Root").await;
    let (status, body) = request(
        test_app(backend.clone(), &sessions),
        "PATCH",
        &format!("/api/admin/users/{target}"),
        Some(serde_json::json!({ "siteRole": "admin" })),
        Some(&admin_cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["siteRole"], serde_json::json!("admin"));
    assert_eq!(body["id"], serde_json::json!(target));
    let (status, body) = request(
        test_app(backend.clone(), &sessions),
        "PATCH",
        &format!("/api/admin/users/{target}"),
        Some(serde_json::json!({ "siteRole": "user" })),
        Some(&admin_cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["siteRole"], serde_json::json!("user"));
    let audit = backend.audit_entries();
    assert_eq!(audit.len(), 2);
    for (entry, action) in audit.iter().zip(["admin.set_role", "admin.set_role"]) {
        let entry: serde_json::Value = serde_json::from_str(entry).unwrap();
        assert_eq!(entry["actor"], serde_json::json!(admin_uid));
        assert_eq!(entry["action"], serde_json::json!(action));
        assert_eq!(entry["target"], serde_json::json!(target));
        assert!(entry["time"].as_u64().is_some());
    }
}

#[tokio::test]
async fn invalid_site_role_is_400_without_audit() {
    let backend = Backend::default();
    let sessions = MemoryStore::default();
    let target = backend.register("Bob", "hash").await;
    let (admin_cookie, _) = admin(&backend, &sessions, "Root").await;
    let (status, body) = request(
        test_app(backend.clone(), &sessions),
        "PATCH",
        &format!("/api/admin/users/{target}"),
        Some(serde_json::json!({ "siteRole": "superuser" })),
        Some(&admin_cookie),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], serde_json::json!("invalid_site_role"));
    assert!(backend.audit_entries().is_empty());
    let row = backend.load_account(&target).await.unwrap().unwrap();
    assert_eq!(row.site_role, "user");
}

#[tokio::test]
async fn unknown_uid_is_404() {
    let backend = Backend::default();
    let sessions = MemoryStore::default();
    let (admin_cookie, _) = admin(&backend, &sessions, "Root").await;
    let (status, body) = request(
        test_app(backend.clone(), &sessions),
        "PATCH",
        "/api/admin/users/no-such-uid",
        Some(serde_json::json!({ "disabled": true })),
        Some(&admin_cookie),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"], serde_json::json!("user_not_found"));
    assert!(backend.audit_entries().is_empty());
}

#[tokio::test]
async fn self_demote_and_self_disable_are_400() {
    let backend = Backend::default();
    let sessions = MemoryStore::default();
    let (admin_cookie, admin_uid) = admin(&backend, &sessions, "Root").await;
    for body in [
        serde_json::json!({ "siteRole": "user" }),
        serde_json::json!({ "disabled": true }),
        serde_json::json!({ "siteRole": "user", "disabled": true }),
    ] {
        let (status, value) = request(
            test_app(backend.clone(), &sessions),
            "PATCH",
            &format!("/api/admin/users/{admin_uid}"),
            Some(body),
            Some(&admin_cookie),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{value}");
        assert_eq!(value["error"], serde_json::json!("self_action_forbidden"));
    }
    let row = backend.load_account(&admin_uid).await.unwrap().unwrap();
    assert_eq!(row.site_role, "admin");
    assert!(!row.disabled);
    assert!(backend.audit_entries().is_empty());
}

#[tokio::test]
async fn disable_revokes_sessions_and_login_is_refused() {
    let backend = Backend::default();
    let sessions = MemoryStore::default();
    let (cookie, sid, uid) = logged_in(&backend, &sessions, "Dave").await;
    let (cookie2, sid2) = cookie_for(&backend, &sessions, &uid).await;
    let (admin_cookie, _) = admin(&backend, &sessions, "Root").await;
    let (status, body) = request(
        test_app(backend.clone(), &sessions),
        "PATCH",
        &format!("/api/admin/users/{uid}"),
        Some(serde_json::json!({ "disabled": true })),
        Some(&admin_cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["disabled"], serde_json::json!(true));
    // Both session records are gone and the index is empty.
    for dead in [&sid, &sid2] {
        let id: tower_sessions::session::Id = dead.parse().unwrap();
        assert!(sessions.load(&id).await.unwrap().is_none());
    }
    assert!(
        PasswordStore::live_session_ids(&backend.accounts, &uid)
            .await
            .unwrap()
            .is_empty()
    );
    drop((cookie, cookie2));
    // A later login is refused with 403 (A01 behavior, verified here).
    let session = test_session(sessions.clone());
    let (status, _, Json(body)) = login(
        axum::extract::State(AuthState::new(
            backend.accounts.clone(),
            AuthConfig {
                local_auth_enabled: true,
                password_min_length: 12,
            },
        )),
        session,
        ClientIp(None),
        axum::Json(LoginRequest {
            username: "Dave".to_owned(),
            password: "anything".to_owned(),
        }),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"], serde_json::json!("account_disabled"));
    // The audit entry records the disable.
    let audit = backend.audit_entries();
    assert_eq!(audit.len(), 1);
    let entry: serde_json::Value = serde_json::from_str(&audit[0]).unwrap();
    assert_eq!(entry["action"], serde_json::json!("admin.disable"));
    assert_eq!(entry["target"], serde_json::json!(uid));
}

#[tokio::test]
async fn enable_clears_disabled_with_audit() {
    let backend = Backend::default();
    let sessions = MemoryStore::default();
    let uid = backend.register("Erin", "hash").await;
    AdminBackend::set_disabled(&backend.accounts, &uid, true)
        .await
        .unwrap();
    let (admin_cookie, admin_uid) = admin(&backend, &sessions, "Root").await;
    let (status, body) = request(
        test_app(backend.clone(), &sessions),
        "PATCH",
        &format!("/api/admin/users/{uid}"),
        Some(serde_json::json!({ "disabled": false })),
        Some(&admin_cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["disabled"], serde_json::json!(false));
    let audit = backend.audit_entries();
    assert_eq!(audit.len(), 1);
    let entry: serde_json::Value = serde_json::from_str(&audit[0]).unwrap();
    assert_eq!(entry["actor"], serde_json::json!(admin_uid));
    assert_eq!(entry["action"], serde_json::json!("admin.enable"));
    assert_eq!(entry["target"], serde_json::json!(uid));
}

#[tokio::test]
async fn no_op_patch_writes_no_audit() {
    let backend = Backend::default();
    let sessions = MemoryStore::default();
    let target = backend.register("Bob", "hash").await;
    let (admin_cookie, _) = admin(&backend, &sessions, "Root").await;
    let (status, body) = request(
        test_app(backend.clone(), &sessions),
        "PATCH",
        &format!("/api/admin/users/{target}"),
        Some(serde_json::json!({ "siteRole": "user", "disabled": false })),
        Some(&admin_cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["siteRole"], serde_json::json!("user"));
    assert!(backend.audit_entries().is_empty());
}

/// Live-Valkey full cycle (list + patch + audit). Ignored by default.
#[ignore = "needs live Valkey: set VALKEY_TEST_URL and run with -- --ignored"]
#[tokio::test]
async fn live_valkey_admin_list_and_disable() {
    use bakasync::routes::admin_store::AdminBackend as _;
    use bakasync::store::Store;

    let url = std::env::var("VALKEY_TEST_URL")
        .expect("VALKEY_TEST_URL must be set (e.g. redis://127.0.0.1:6399)");
    let store = Store::connect(&url).await.expect("connect to Valkey");
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let name = format!("a07-admin-{stamp}");
    let uid = match bakasync::auth::accounts::register_account(&store, &name, "argon2id-hash")
        .await
        .expect("register")
    {
        RegisterOutcome::Created { uid } => uid,
        RegisterOutcome::NameTaken => panic!("fresh name taken"),
    };
    let rows = store.list_accounts().await.expect("list");
    assert!(rows.iter().any(|row| row.uid == uid));
    store.set_disabled(&uid, true).await.expect("disable");
    let row = store.load_account(&uid).await.expect("load").unwrap();
    assert!(row.disabled);
    store.set_disabled(&uid, false).await.expect("enable");
    // Cleanup: remove the name claim and the row.
    let name_key = bakasync::store::keys::user_name(&name);
    let user_key = bakasync::store::keys::user(&uid);
    store.del(&name_key).await.expect("cleanup name");
    store.del(&user_key).await.expect("cleanup row");
}
