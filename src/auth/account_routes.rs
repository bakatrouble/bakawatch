//! Add-or-change password endpoint (`PLAN.md` §2.10):
//! `POST /api/account/password {currentPassword?, newPassword}`.
//!
//! A user with a password must send the current one (argon2id
//! constant-time verify via [`local`]); an OIDC-only user (empty hash)
//! adds one without it. The new password must reach
//! [`effective_password_min`](local::effective_password_min). Success
//! stores the new argon2id hash, revokes every other session of the user,
//! and keeps the current session. Logged-in only: no session is `401`.

use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::post,
};
use serde::Deserialize;
use serde_json::json;
use tower_sessions::{Session, SessionStore, session::Id};

use super::accounts::{AccountStore, FakeAccountStore, StoredAccount};
use super::caller;
use super::local;
use super::routes::AuthConfig;
use super::sessions::user_sessions_key;
use crate::realtime::argon::{hash_account_password_async, verify_account_password_async};
use crate::store::{Store, keys};

/// `POST /api/account/password` request body (camelCase, §2.10).
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct PasswordRequest {
    /// Required when the account already has a password hash.
    #[serde(rename = "currentPassword", default)]
    pub current_password: Option<String>,
    /// Must reach the configured minimum (floor 8).
    #[serde(rename = "newPassword")]
    pub new_password: String,
}

/// Account writes plus the per-user session index the password change
/// needs. Implemented for [`Store`] (Valkey) and [`FakeAccountStore`].
pub trait PasswordStore: AccountStore {
    /// Overwrite the `password_hash` field of `user:{uid}`.
    fn set_password_hash(
        &self,
        uid: &str,
        hash: &str,
    ) -> impl std::future::Future<Output = Result<(), Self::Error>> + Send;
    /// Record `sid` as live for `uid` (`user:{uid}:sessions` SET).
    fn track_session(
        &self,
        uid: &str,
        sid: &str,
    ) -> impl std::future::Future<Output = Result<(), Self::Error>> + Send;
    /// Live session ids tracked for `uid`.
    fn live_session_ids(
        &self,
        uid: &str,
    ) -> impl std::future::Future<Output = Result<Vec<String>, Self::Error>> + Send;
    /// Drop `sid` from `uid`'s index; no-op when absent.
    fn forget_session(
        &self,
        uid: &str,
        sid: &str,
    ) -> impl std::future::Future<Output = Result<(), Self::Error>> + Send;
}

impl PasswordStore for Store {
    async fn set_password_hash(&self, uid: &str, hash: &str) -> Result<(), Self::Error> {
        self.hset(&keys::user(uid), "password_hash", hash).await
    }

    async fn track_session(&self, uid: &str, sid: &str) -> Result<(), Self::Error> {
        // The backfill write also refreshes the index TTL, like the
        // session-store scripts, so a live account's index never expires.
        const SCRIPT: &str = r#"redis.call("SADD", KEYS[1], ARGV[1])
redis.call("EXPIRE", KEYS[1], ARGV[2])
return 1"#;
        let key = user_sessions_key(uid);
        let ttl = crate::auth::sessions::USER_SESSIONS_TTL_SECS.to_string();
        let _: i64 = self
            .eval(SCRIPT, &[key.as_str()], &[sid, ttl.as_str()])
            .await?;
        Ok(())
    }

    async fn live_session_ids(&self, uid: &str) -> Result<Vec<String>, Self::Error> {
        const SCRIPT: &str = r#"return redis.call("SMEMBERS", KEYS[1])"#;
        let key = user_sessions_key(uid);
        let empty: &[&str] = &[];
        self.eval(SCRIPT, &[key.as_str()], empty).await
    }

    async fn forget_session(&self, uid: &str, sid: &str) -> Result<(), Self::Error> {
        const SCRIPT: &str = r#"redis.call("SREM", KEYS[1], ARGV[1]) return 1"#;
        let key = user_sessions_key(uid);
        let _: i64 = self.eval(SCRIPT, &[key.as_str()], &[sid]).await?;
        Ok(())
    }
}

impl PasswordStore for FakeAccountStore {
    async fn set_password_hash(&self, uid: &str, hash: &str) -> Result<(), Self::Error> {
        FakeAccountStore::overwrite_password_hash(self, uid, hash);
        Ok(())
    }

    async fn track_session(&self, uid: &str, sid: &str) -> Result<(), Self::Error> {
        FakeAccountStore::track_session(self, uid, sid);
        Ok(())
    }

    async fn live_session_ids(&self, uid: &str) -> Result<Vec<String>, Self::Error> {
        Ok(FakeAccountStore::session_ids(self, uid))
    }

    async fn forget_session(&self, uid: &str, sid: &str) -> Result<(), Self::Error> {
        FakeAccountStore::forget_session(self, uid, sid);
        Ok(())
    }
}

/// Shared handler state: account rows + session index, live session
/// records, and config. `T` deletes the revoked records.
#[derive(Debug, Clone)]
pub struct PasswordState<A, T> {
    /// Account rows and the `user:{uid}:sessions` index.
    pub backend: A,
    /// Live session records (deleted on revoke).
    pub sessions: T,
    /// Copied from [`ServeConfig`](crate::config::ServeConfig) at startup.
    pub config: AuthConfig,
}

impl<A, T> PasswordState<A, T> {
    /// Build handler state from a backend, a session store, and config.
    pub fn new(backend: A, sessions: T, config: AuthConfig) -> Self {
        Self {
            backend,
            sessions,
            config,
        }
    }
}

fn err(status: StatusCode, code: &str, message: &str) -> Response {
    (status, Json(json!({ "error": code, "message": message }))).into_response()
}

fn internal_error() -> Response {
    err(
        StatusCode::INTERNAL_SERVER_ERROR,
        "internal_error",
        "authentication backend unavailable",
    )
}

/// `POST /api/account/password`: add (OIDC-only) or change (local) the
/// password. `204` on success; the current session survives, every other
/// session of the user is deleted and untracked.
#[utoipa::path(
    post,
    path = "/api/account/password",
    request_body = PasswordRequest,
    responses(
        (status = 204, description = "Password set; other sessions revoked"),
        (status = 400, description = "Missing current password or short new password", body = serde_json::Value),
        (status = 401, description = "No session", body = serde_json::Value),
        (status = 403, description = "Local accounts disabled, or wrong current password", body = serde_json::Value),
        (status = 500, description = "Authentication backend unavailable", body = serde_json::Value)
    )
)]
pub async fn change_password<A, T>(
    State(state): State<PasswordState<A, T>>,
    session: Session,
    Json(body): Json<PasswordRequest>,
) -> Response
where
    A: PasswordStore + Clone + Send + Sync + 'static,
    T: SessionStore + Clone + Send + Sync + 'static,
{
    if !state.config.local_auth_enabled {
        return err(
            StatusCode::FORBIDDEN,
            "local_auth_disabled",
            "local accounts are disabled",
        );
    }
    // Disabled accounts and missing rows resolve to anonymous (§2.10: a
    // disabled account cannot act), hence `401` like an absent session.
    let account: StoredAccount = match caller::session_account(&state.backend, &session).await {
        Err(_) => return internal_error(),
        Ok(None) => {
            return err(
                StatusCode::UNAUTHORIZED,
                "unauthenticated",
                "authentication required",
            );
        }
        Ok(Some(row)) => row,
    };
    if !account.password_hash.is_empty() {
        let Some(current) = body.current_password.as_deref() else {
            return err(
                StatusCode::BAD_REQUEST,
                "current_password_required",
                "current password is required",
            );
        };
        match verify_account_password_async(current, &account.password_hash).await {
            Ok(true) => {}
            Ok(false) => {
                tracing::debug!(outcome = "invalid_current_password", user = %crate::telemetry::redact("username", &account.username), "password change");
                return err(
                    StatusCode::FORBIDDEN,
                    "invalid_current_password",
                    "current password is incorrect",
                );
            }
            // Blocking failure: fail closed with 500, never a change.
            Err(_) => return internal_error(),
        }
    }
    let min = local::effective_password_min(state.config.password_min_length);
    if (body.new_password.chars().count() as u32) < min {
        return err(
            StatusCode::BAD_REQUEST,
            "password_too_short",
            &format!("password must be at least {min} characters"),
        );
    }
    let hash = match hash_account_password_async(&body.new_password).await {
        Ok(hash) => hash,
        Err(_) => return internal_error(),
    };
    if state
        .backend
        .set_password_hash(&account.uid, &hash)
        .await
        .is_err()
    {
        return internal_error();
    }
    // The current session id must be known: revoking without it could
    // delete the caller's own session. Middleware sessions always carry
    // one (login cycles the id); `None` is a backend failure.
    let Some(current_id) = session.id() else {
        return internal_error();
    };
    let current_sid = current_id.to_string();
    let live = match state.backend.live_session_ids(&account.uid).await {
        Err(_) => return internal_error(),
        Ok(live) => live,
    };
    for sid in live {
        if sid == current_sid {
            continue;
        }
        // Unparseable members are index litter: drop them from the set
        // even though no record can be deleted for them.
        if let Ok(id) = sid.parse::<Id>()
            && state.sessions.delete(&id).await.is_err()
        {
            return internal_error();
        }
        if state
            .backend
            .forget_session(&account.uid, &sid)
            .await
            .is_err()
        {
            return internal_error();
        }
    }
    // Backfill: the current session may predate the index (created before
    // the SET existed) or have been missed; it stays valid either way.
    if state
        .backend
        .track_session(&account.uid, &current_sid)
        .await
        .is_err()
    {
        return internal_error();
    }
    tracing::info!(outcome = "changed", user = %crate::telemetry::redact("userId", &account.uid), "password change");
    StatusCode::NO_CONTENT.into_response()
}

/// Route for the password endpoint. The caller wraps the merged app in the
/// [`session_layer`](super::sessions::session_layer) middleware.
pub fn router<A, T>(state: PasswordState<A, T>) -> Router
where
    A: PasswordStore + Clone + Send + Sync + 'static,
    T: SessionStore + Clone + Send + Sync + 'static,
{
    Router::new()
        .route("/api/account/password", post(change_password::<A, T>))
        .with_state(state)
}
