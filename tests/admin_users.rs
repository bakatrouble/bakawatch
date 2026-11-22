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

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented
)]
// Test-only crate: tests fail loudly on bugs instead of threading typed
// errors everywhere (see `Cargo.toml [lints]`).

use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{Request, StatusCode};
use tower::ServiceExt as _;
use tower_sessions::{MemoryStore, SessionManagerLayer, SessionStore as _, cookie::SameSite};

mod support;

use bakasync_api::routes::admin::{AdminState, router};
use bakasync_api::routes::auth::{AuthConfig, AuthState, ClientIp, login};
use bakasync_api::schema::auth::LoginRequest;
use bakasync_api::session::layer::SESSION_COOKIE_NAME;
use bakasync_auth::sessions::{login_session, test_session};
use bakasync_domain::accounts::AccountRepo;
use bakasync_domain::accounts::PasswordStore;
use bakasync_domain::accounts::{AccountStore, RegisterOutcome, StoredAccount, register_account};
use bakasync_domain::identities::{ClaimOidcOutcome, NewOidcAccount, OidcStore};
use bakasync_store::AuditLog;
use bakasync_store::admin::AdminBackend;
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
        new: bakasync_domain::accounts::NewAccount<'_>,
    ) -> Result<bakasync_domain::accounts::ClaimOutcome, Self::Error> {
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

#[allow(clippy::unused_async_trait_impl)] // in-memory fake of an async store trait; nothing to await.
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

    async fn list_room_states(
        &self,
    ) -> Result<Vec<bakasync_domain::state::RoomState>, Self::Error> {
        Ok(Vec::new())
    }

    async fn append_audit(&self, entry_json: &str) -> Result<(), Self::Error> {
        self.audit.lock().unwrap().push(entry_json.to_owned());
        Ok(())
    }
}

/// Repositories over the same wrapper: account rows delegate to
/// the in-process backend, the audit list goes to the recorded list.
impl AccountRepo for Backend {
    type Error = String;

    async fn create_account(
        &self,
        username: &str,
        password_hash: &str,
    ) -> Result<RegisterOutcome, Self::Error> {
        match register_account(&self.accounts, username, password_hash).await? {
            RegisterOutcome::Created { uid } => {
                self.uids.lock().unwrap().push(uid.clone());
                Ok(RegisterOutcome::Created { uid })
            }
            RegisterOutcome::NameTaken => Ok(RegisterOutcome::NameTaken),
        }
    }

    async fn find_by_username(&self, username: &str) -> Result<Option<StoredAccount>, Self::Error> {
        self.accounts.find_by_username(username).await
    }

    async fn find_by_uid(&self, uid: &str) -> Result<Option<StoredAccount>, Self::Error> {
        self.accounts.find_by_uid(uid).await
    }

    async fn set_disabled(&self, uid: &str, disabled: bool) -> Result<(), Self::Error> {
        AdminBackend::set_disabled(&self.accounts, uid, disabled).await
    }

    async fn password_hash(&self, uid: &str) -> Result<Option<String>, Self::Error> {
        self.accounts.password_hash(uid).await
    }

    async fn set_password_hash(&self, uid: &str, hash: &str) -> Result<(), Self::Error> {
        AccountRepo::set_password_hash(&self.accounts, uid, hash).await
    }

    async fn set_display_name(&self, uid: &str, name: Option<&str>) -> Result<(), Self::Error> {
        AccountRepo::set_display_name(&self.accounts, uid, name).await
    }

    async fn delete_account(&self, uid: &str) -> Result<bool, Self::Error> {
        AccountRepo::delete_account(&self.accounts, uid).await
    }
}

#[allow(clippy::unused_async_trait_impl)] // in-memory fake of an async store trait; nothing to await.
impl AuditLog for Backend {
    type Error = String;

    async fn append_audit(&self, entry_json: &str) -> Result<(), Self::Error> {
        AdminBackend::append_audit(self, entry_json).await
    }

    async fn list_audit(&self, offset: usize, limit: usize) -> Result<Vec<String>, Self::Error> {
        Ok(self
            .audit
            .lock()
            .unwrap()
            .iter()
            .skip(offset)
            .take(limit)
            .cloned()
            .collect())
    }
}

fn test_app(backend: Backend, sessions: &MemoryStore) -> axum::Router {
    let layer = SessionManagerLayer::new(sessions.clone())
        .with_name(SESSION_COOKIE_NAME)
        .with_http_only(true)
        .with_same_site(SameSite::Lax)
        .with_secure(false);
    axum::Router::new()
        .nest("/api", router(AdminState::new(backend, sessions.clone())))
        .layer(layer)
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

#[path = "admin_users/authz_tests.rs"]
mod authz_tests;
#[path = "admin_users/list_tests.rs"]
mod list_tests;
#[path = "admin_users/patch_tests.rs"]
mod patch_tests;
