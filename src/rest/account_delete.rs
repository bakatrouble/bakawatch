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
use tower_sessions::{Session, SessionStore, session::Id};

use crate::http_problem::{problem_response, problem_response_typed, problem_type};

use super::account_routes::{PasswordState, internal_error_response, unauthenticated_response};
use crate::auth::accounts::PasswordStore;
use crate::auth::caller;
use crate::realtime::argon::verify_account_password_async;
use crate::rest::schema::account_delete::DeleteAccountRequest;
use crate::rest::schema::problem::OwnedRoomsProblem;
use crate::storage::{AccountRepo, RoomRegistry};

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

/// Delete your account.
/// Refused while the user still owns rooms (the response lists them).
/// `200 {ok:true}` on success.
/// @route DELETE /api/account
/// @tag Account
/// @scope http
/// @security sessionCookie
/// @body optional $DeleteAccountRequest "Password or typed-name confirmation"
/// @return 200: $DeleteAccountResponse "Account deleted"
/// @return 400: $OwnedRoomsProblem application/problem+json "Owned rooms block deletion, or bad confirmation"
/// @return 401: $ProblemBody application/problem+json "No session"
/// @return 403: $ProblemBody application/problem+json "Wrong password or wrong typed name"
/// @return 500: $ProblemBody application/problem+json "Authentication backend unavailable"
pub async fn delete_account<A, T>(
    State(state): State<PasswordState<A, T>>,
    session: Session,
    body: Option<Json<DeleteAccountRequest>>,
) -> Response
where
    A: AccountRepo + PasswordStore + RoomRegistry + Clone + Send + Sync + 'static,
    T: SessionStore + Clone + Send + Sync + 'static,
{
    let account = match caller::session_account(&state.backend, &session).await {
        Err(_) => return internal_error_response(),
        Ok(None) => return unauthenticated_response(),
        Ok(Some(row)) => row,
    };
    let body = body.map(|b| b.0).unwrap_or(DeleteAccountRequest {
        current_password: None,
        typed_username: None,
    });
    // Owned rooms block deletion; list them so the dialog can name them.
    let owned: Vec<String> = match state.backend.list_owned_rooms(&account.uid).await {
        Err(_) => return internal_error_response(),
        Ok(rooms) => rooms
            .into_iter()
            .map(|r| crate::realtime::state::public_slug(&r).to_owned())
            .collect(),
    };
    if !owned.is_empty() {
        let mut sorted = owned;
        sorted.sort();
        let body = OwnedRoomsProblem {
            ty: problem_type("owned_rooms"),
            title: StatusCode::BAD_REQUEST
                .canonical_reason()
                .unwrap_or("Unknown")
                .to_owned(),
            status: StatusCode::BAD_REQUEST.as_u16(),
            detail: Some("delete or transfer owned rooms first".to_owned()),
            error: "owned_rooms".to_owned(),
            rooms: sorted,
        };
        return problem_response_typed(StatusCode::BAD_REQUEST, &body, HeaderMap::new());
    }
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
                return err(
                    StatusCode::FORBIDDEN,
                    "invalid_current_password",
                    "current password is incorrect",
                );
            }
            Err(_) => return internal_error_response(),
        }
    } else if body
        .typed_username
        .as_deref()
        .unwrap_or("")
        .trim()
        .to_lowercase()
        != account.username.to_lowercase()
    {
        return err(
            StatusCode::FORBIDDEN,
            "confirmation_mismatch",
            "typed name does not match the account",
        );
    }
    // Revoke every session record, then drop the account data.
    let live: Vec<String> = match state.backend.live_session_ids(&account.uid).await {
        Err(_) => return internal_error_response(),
        Ok(live) => live,
    };
    for sid in &live {
        if let Ok(id) = sid.parse::<Id>()
            && state.sessions.delete(&id).await.is_err()
        {
            return internal_error_response();
        }
        if state
            .backend
            .forget_session(&account.uid, sid)
            .await
            .is_err()
        {
            return internal_error_response();
        }
    }
    match state.backend.delete_account(&account.uid).await {
        Err(_) | Ok(false) => return internal_error_response(),
        Ok(true) => {}
    }
    let _ = session.delete().await;
    tracing::info!(outcome = "deleted", user = %crate::telemetry::redact("userId", &account.uid), "account delete");
    (StatusCode::OK, Json(DeleteAccountResponse { ok: true })).into_response()
}
