//! `DELETE /api/account`: delete the logged-in account. Refused while
//! the user still owns any room (the answer lists them). Local accounts
//! re-check the password; OIDC-only accounts confirm with the typed
//! username. Removes the row, name key, identities, OIDC links, and all
//! sessions, then logs out. Telemetry logs only the hashed user id.

use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use serde::Serialize;
use tower_sessions::Session;

use bakasync_auth::account::DeleteError;

use super::account_routes::{PasswordState, internal_error_response, unauthenticated_response};
use crate::routes::http_problem::{problem_response, problem_response_typed, problem_type};
use bakasync_schema::http::account_delete::DeleteAccountRequest;
use bakasync_schema::http::problem::ProblemBody;

/// Success body for `DELETE /api/account`.
/// @openapi
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct DeleteAccountResponse {
    /// Always `true` when the account is deleted.
    pub ok: bool,
}

fn err(status: StatusCode, code: &str, message: &str) -> Response {
    problem_response(status, code, Some(message))
}

fn delete_error_response(error: DeleteError) -> Response {
    match error {
        DeleteError::Unauthenticated => unauthenticated_response(),
        DeleteError::CurrentPasswordRequired => err(
            StatusCode::BAD_REQUEST,
            "current_password_required",
            "current password is required",
        ),
        DeleteError::InvalidCurrentPassword => err(
            StatusCode::FORBIDDEN,
            "invalid_current_password",
            "current password is incorrect",
        ),
        DeleteError::ConfirmationMismatch => err(
            StatusCode::FORBIDDEN,
            "confirmation_mismatch",
            "typed name does not match the account",
        ),
        DeleteError::OwnedRooms(rooms) => {
            let body = ProblemBody {
                ty: problem_type("owned_rooms"),
                title: StatusCode::BAD_REQUEST
                    .canonical_reason()
                    .unwrap_or("Unknown")
                    .to_owned(),
                status: StatusCode::BAD_REQUEST.as_u16(),
                detail: Some("delete or transfer owned rooms first".to_owned()),
                error: "owned_rooms".to_owned(),
                rooms: Some(rooms),
            };
            problem_response_typed(StatusCode::BAD_REQUEST, &body, &HeaderMap::new())
        }
        DeleteError::Internal => internal_error_response(),
    }
}

/// Delete your account.
/// Refused while the user still owns rooms (the response lists them).
/// `200 {ok:true}` on success.
/// @route DELETE /api/account
/// @tag Account
/// @scope http
/// @security sessionCookie
/// @body optional $DeleteAccountRequest "Password or typed-name confirmation"
/// @return 200: $DeleteAccountResponse "Account deleted"
/// @return 400: $ProblemBody application/problem+json "Owned rooms block deletion, or bad confirmation"
/// @return 401: $ProblemBody application/problem+json "No session"
/// @return 403: $ProblemBody application/problem+json "Wrong password or wrong typed name"
/// @return 500: $ProblemBody application/problem+json "Authentication backend unavailable"
pub async fn delete_account(
    State(state): State<PasswordState>,
    session: Session,
    body: Option<Json<DeleteAccountRequest>>,
) -> Response {
    let body = body.map_or(
        DeleteAccountRequest {
            current_password: None,
            typed_username: None,
        },
        |b| b.0,
    );
    let result = bakasync_auth::account::delete_account(
        &state.store.accounts,
        &state.store.rooms,
        &state.sessions,
        &session,
        body.current_password.as_deref(),
        body.typed_username.as_deref(),
    )
    .await;
    match result {
        Ok(()) => (StatusCode::OK, Json(DeleteAccountResponse { ok: true })).into_response(),
        Err(error) => delete_error_response(error),
    }
}
