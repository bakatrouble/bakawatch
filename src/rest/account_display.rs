//! `POST /api/account/display-name`: set or clear the optional account
//! display name. Usernames stay fixed; this name is shown in the header
//! menu and in room presence, falling back to the username when unset.

use axum::{
    Json,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use tower_sessions::Session;

use super::account_routes::{PasswordState, internal_error_response, unauthenticated_response};
use crate::auth::accounts::{AccountDisplayNameError, validate_account_display_name};
use crate::auth::caller;
use crate::http_problem::problem_response;
use crate::rest::schema::account_display::{DisplayNameRequest, DisplayNameResponse};
use crate::storage::AccountRepo;

fn invalid(code: &str, message: &str) -> Response {
    problem_response(StatusCode::BAD_REQUEST, code, Some(message))
}

/// Set or clear your display name.
/// Stores the trimmed name (`null` clears back to the username).
/// `200` with the stored value; `400` on invalid input.
/// @route POST /api/account/display-name
/// @tag Account
/// @scope http
/// @security sessionCookie
/// @body $DisplayNameRequest "Display name to store"
/// @return 200: $DisplayNameResponse "Display name stored"
/// @return 400: $ProblemBody application/problem+json "Invalid display name"
/// @return 401: $ProblemBody application/problem+json "No session"
/// @return 500: $ProblemBody application/problem+json "Authentication backend unavailable"
pub async fn set_display_name<A, T>(
    State(state): State<PasswordState<A, T>>,
    session: Session,
    Json(body): Json<DisplayNameRequest>,
) -> Response
where
    A: AccountRepo + Clone + Send + Sync + 'static,
    T: Clone + Send + Sync + 'static,
{
    let account = match caller::session_account(&state.backend, &session).await {
        Err(_) => return internal_error_response(),
        Ok(None) => return unauthenticated_response(),
        Ok(Some(row)) => row,
    };
    let stored = match validate_account_display_name(body.display_name.as_deref()) {
        Ok(stored) => stored,
        Err(AccountDisplayNameError::TooLong) => {
            return invalid(
                "invalid_display_name",
                "display name must be at most 64 characters",
            );
        }
        Err(AccountDisplayNameError::InvalidCharacters) => {
            return invalid(
                "invalid_display_name",
                "display name must not contain control characters",
            );
        }
    };
    if state
        .backend
        .set_display_name(&account.uid, stored.as_deref())
        .await
        .is_err()
    {
        return internal_error_response();
    }
    tracing::info!(outcome = "changed", user = %crate::telemetry::redact("userId", &account.uid), "display name change");
    (
        StatusCode::OK,
        Json(DisplayNameResponse {
            display_name: stored,
        }),
    )
        .into_response()
}
