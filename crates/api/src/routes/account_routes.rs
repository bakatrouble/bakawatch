//! Account endpoints: `POST /api/account/password`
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

use crate::routes::http_problem::problem_response;
use tower_sessions::{Session, SessionStore};

use super::auth::AuthConfig;
use crate::schema::account_routes::PasswordRequest;
use bakasync_auth::account::ChangeError;
use bakasync_domain::accounts::AccountRepo;
use bakasync_domain::accounts::PasswordStore;

pub use bakasync_store::password::TRACK_SESSION_SCRIPT;

/// Shared handler state: account rows + session index, live session
/// records, and config. `T` deletes the revoked records.
#[derive(Debug, Clone)]
pub struct PasswordState<A, T> {
    /// Account rows and the `user:{uid}:sessions` index.
    pub backend: A,
    /// Live session records (deleted on revoke).
    pub sessions: T,
    /// Copied from [`ServeConfig`](bakasync_config::ServeConfig) at startup.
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

fn change_error_response(error: &ChangeError) -> Response {
    match error {
        ChangeError::Unauthenticated => unauthenticated_response(),
        ChangeError::CurrentPasswordRequired => err(
            StatusCode::BAD_REQUEST,
            "current_password_required",
            "current password is required",
        ),
        ChangeError::InvalidCurrentPassword => err(
            StatusCode::FORBIDDEN,
            "invalid_current_password",
            "current password is incorrect",
        ),
        ChangeError::PasswordTooShort { min } => err(
            StatusCode::BAD_REQUEST,
            "password_too_short",
            &format!("password must be at least {min} characters"),
        ),
        ChangeError::Internal => internal_error(),
    }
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
    let result = bakasync_auth::account::change_password(
        &state.backend,
        &state.sessions,
        &session,
        body.current_password.as_deref(),
        &body.new_password,
        state.config.password_min_length,
    )
    .await;
    match result {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => change_error_response(&error),
    }
}

/// Route for the account endpoints. The caller wraps the merged app in the
/// [`session_layer`](crate::session::layer::session_layer) middleware.
pub fn router<A, T>(state: PasswordState<A, T>) -> Router
where
    A: AccountRepo + PasswordStore + bakasync_store::RoomRegistry + Clone + Send + Sync + 'static,
    T: SessionStore + Clone + Send + Sync + 'static,
{
    Router::new()
        .route("/account/password", post(change_password::<A, T>))
        .route(
            "/account/display-name",
            post(super::account_display::set_display_name::<A, T>),
        )
        .route(
            "/account",
            delete(super::account_delete::delete_account::<A, T>),
        )
        .with_state(state)
}
