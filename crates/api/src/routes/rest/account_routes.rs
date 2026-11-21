//! Account endpoints (`PLAN.md` §2.10): `POST /api/account/password`
//! `{currentPassword?, newPassword}`, `POST /api/account/display-name`
//! `{displayName?}`, and `DELETE /api/account`.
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
    routing::{delete, post},
};

use crate::routes::rest::http_problem::problem_response;
use tower_sessions::{Session, SessionStore, session::Id};

use super::auth::AuthConfig;
use crate::routes::rest::schema::account_routes::PasswordRequest;
use crate::auth::accounts::{PasswordStore, StoredAccount};
use crate::auth::caller;
use crate::auth::local;
use bakasync_store::AccountRepo;
use bakasync_ws::realtime::argon::{hash_account_password_async, verify_account_password_async};

pub use bakasync_store::password::TRACK_SESSION_SCRIPT;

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

pub(crate) fn err(status: StatusCode, code: &str, message: &str) -> Response {
    problem_response(status, code, Some(message))
}

pub(crate) fn internal_error() -> Response {
    err(
        StatusCode::INTERNAL_SERVER_ERROR,
        "internal_error",
        "authentication backend unavailable",
    )
}

pub(crate) fn internal_error_response() -> Response {
    internal_error()
}

pub(crate) fn unauthenticated_response() -> Response {
    err(
        StatusCode::UNAUTHORIZED,
        "unauthenticated",
        "authentication required",
    )
}

/// Add or change your password.
/// Adds one for OIDC-only accounts, changes it for local ones. `204` on
/// success; the current session survives, every other session of the user
/// is deleted and untracked.
/// @route POST /api/account/password
/// @tag Account
/// @scope http
/// @security sessionCookie
/// @body $PasswordRequest "Current and new password"
/// @return 204: "Password set; other sessions revoked"
/// @return 400: $ProblemBody application/problem+json "Missing current password or short new password"
/// @return 401: $ProblemBody application/problem+json "No session"
/// @return 403: $ProblemBody application/problem+json "Local accounts disabled, or wrong current password"
/// @return 500: $ProblemBody application/problem+json "Authentication backend unavailable"
pub async fn change_password<A, T>(
    State(state): State<PasswordState<A, T>>,
    session: Session,
    Json(body): Json<PasswordRequest>,
) -> Response
where
    A: AccountRepo + PasswordStore + Clone + Send + Sync + 'static,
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
    if PasswordStore::set_password_hash(&state.backend, &account.uid, &hash)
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

/// Route for the account endpoints. The caller wraps the merged app in the
/// [`session_layer`](super::sessions::session_layer) middleware.
pub fn router<A, T>(state: PasswordState<A, T>) -> Router
where
    A: AccountRepo + PasswordStore + bakasync_store::RoomRegistry + Clone + Send + Sync + 'static,
    T: SessionStore + Clone + Send + Sync + 'static,
{
    Router::new()
        .route("/api/account/password", post(change_password::<A, T>))
        .route(
            "/api/account/display-name",
            post(super::account_display::set_display_name::<A, T>),
        )
        .route(
            "/api/account",
            delete(super::account_delete::delete_account::<A, T>),
        )
        .with_state(state)
}
