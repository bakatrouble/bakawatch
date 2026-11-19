//! `POST /api/account/display-name`: set or clear the optional account
//! display name. Usernames stay fixed; this name is shown in the header
//! menu and in room presence, falling back to the username when unset.

use axum::{
    Json,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use tower_sessions::Session;

use super::account_routes::{PasswordState, internal_error_response, unauthenticated_response};
use super::accounts::{AccountDisplayNameError, validate_account_display_name};
use super::caller;
use crate::storage::AccountRepo;

/// Request body: `null` (or blank) clears back to the username.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct DisplayNameRequest {
    /// Trimmed, max 64 chars, no control characters.
    #[serde(rename = "displayName", default)]
    pub display_name: Option<String>,
}

/// Success body: the stored name (`null` when cleared).
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct DisplayNameResponse {
    /// Stored display name, `None` renders as `null`.
    #[serde(rename = "displayName")]
    pub display_name: Option<String>,
}

fn invalid(code: &str, message: &str) -> Response {
    (
        StatusCode::BAD_REQUEST,
        Json(serde_json::json!({ "error": code, "message": message })),
    )
        .into_response()
}

/// Set or clear the display name. `200` with the stored value.
#[utoipa::path(
    post,
    path = "/api/account/display-name",
    request_body = DisplayNameRequest,
    responses(
        (status = 200, description = "Display name stored", body = DisplayNameResponse),
        (status = 400, description = "Invalid display name", body = serde_json::Value),
        (status = 401, description = "No session", body = serde_json::Value),
        (status = 500, description = "Authentication backend unavailable", body = serde_json::Value)
    )
)]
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
