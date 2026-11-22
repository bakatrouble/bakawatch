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
use crate::routes::http_problem::problem_response;
use crate::schema::account_display::DisplayNameBody;
use bakasync_auth::account::DisplayNameError;
use bakasync_domain::accounts::AccountRepo;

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
/// @body $DisplayNameBody "Display name to store"
/// @return 200: $DisplayNameBody "Display name stored"
/// @return 400: $ProblemBody application/problem+json "Invalid display name"
/// @return 401: $ProblemBody application/problem+json "No session"
/// @return 500: $ProblemBody application/problem+json "Authentication backend unavailable"
pub async fn set_display_name<A, T>(
    State(state): State<PasswordState<A, T>>,
    session: Session,
    Json(body): Json<DisplayNameBody>,
) -> Response
where
    A: AccountRepo + Clone + Send + Sync + 'static,
    T: Clone + Send + Sync + 'static,
{
    let result = bakasync_auth::account::set_display_name(
        &state.backend,
        &session,
        body.display_name.as_deref(),
    )
    .await;
    match result {
        Ok(stored) => (
            StatusCode::OK,
            Json(DisplayNameBody {
                display_name: stored,
            }),
        )
            .into_response(),
        Err(DisplayNameError::Unauthenticated) => unauthenticated_response(),
        Err(DisplayNameError::TooLong) => invalid(
            "invalid_display_name",
            "display name must be at most 64 characters",
        ),
        Err(DisplayNameError::InvalidCharacters) => invalid(
            "invalid_display_name",
            "display name must not contain control characters",
        ),
        Err(DisplayNameError::Internal) => internal_error_response(),
    }
}
