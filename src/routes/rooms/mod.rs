//! `DELETE /api/rooms/{id}`: room deletion (`PLAN.md` §2.10, T25).
//!
//! Body `{confirm: "<slug>", userId?, userSecret?}`: `confirm` must equal
//! the room slug exactly. The caller is the owner — the session account, or
//! the anonymous `userId + userSecret` pair (T06) for anonymous-owned rooms —
//! or a site admin. Wrong confirm is `400 confirm_mismatch`, neither owner
//! nor admin is `403 forbidden`, unknown room is `404 room_not_found`, and
//! success is `204` with no body. Admin deletions of someone else's room
//! write to `audit:admin` (see [`crate::realtime::delete`]).

#[cfg(test)]
#[allow(dead_code)]
#[allow(clippy::duplicate_mod)]
#[path = "../../../tests/support/kevy_store.rs"]
mod kevy_store;
use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::delete,
};
use serde::Deserialize;
use serde_json::json;
use tower_sessions::Session;

use crate::auth::accounts::AccountStore;
use crate::auth::caller;
use crate::realtime::admission::Caller;
use crate::realtime::delete::{self, DeleteError};
use crate::realtime::delete_store::DeleteStore;
use crate::realtime::dispatch::s2c::room_deleted_event;
use crate::store::Store;
use crate::ws::{FanoutEvent, WsState};

/// `DELETE /api/rooms/{id}` JSON body. Anonymous owners pass their
/// browser-kept pair; logged-in callers only need `confirm`.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DeleteRequest {
    /// Must equal the room slug exactly.
    pub confirm: String,
    /// Anonymous owner id (ignored when a session is present).
    #[serde(default)]
    pub user_id: Option<String>,
    /// Anonymous owner secret (ignored when a session is present).
    #[serde(default)]
    pub user_secret: Option<String>,
}

/// Shared handler state: the room backend plus the account backend.
#[derive(Debug, Clone)]
pub struct RoomsState<S = Store, A = Store> {
    /// Room keys backend (Valkey in prod, fake in tests).
    pub rooms: S,
    /// Account backend for the session → caller mapping.
    pub accounts: A,
    /// Live socket handles (fan-out + registry). `None` in unit tests and
    /// in servers started without WS state: deletion still removes the room
    /// but no socket is notified. Production always sets this (see
    /// `main.rs`), so connected sockets receive `room:deleted` and close
    /// (PLAN §2.10) no matter which surface deleted the room.
    pub ws: Option<WsState>,
}

impl<S, A> RoomsState<S, A> {
    /// Build handler state from a room backend and an account backend.
    pub fn new(rooms: S, accounts: A) -> Self {
        Self {
            rooms,
            accounts,
            ws: None,
        }
    }

    /// Attach the live socket handles so deletion notifies member sockets.
    pub fn with_ws(mut self, ws: WsState) -> Self {
        self.ws = Some(ws);
        self
    }
}

fn err(status: StatusCode, code: &str) -> Response {
    (status, Json(json!({ "error": code }))).into_response()
}

/// `DELETE /api/rooms/{id}`. Auth (403) is checked before confirm (400):
/// a non-owner always gets 403 regardless of the confirm value.
#[utoipa::path(
    delete,
    path = "/api/rooms/{id}",
    params(("id" = String, Path, description = "Room slug")),
    request_body = DeleteRequest,
    responses(
        (status = 204, description = "Room deleted"),
        (status = 400, description = "Confirm does not match the slug", body = serde_json::Value),
        (status = 403, description = "Neither owner nor admin", body = serde_json::Value),
        (status = 404, description = "Unknown room", body = serde_json::Value),
        (status = 500, description = "Store failure", body = serde_json::Value)
    )
)]
pub async fn delete_room_handler<S, A>(
    State(state): State<RoomsState<S, A>>,
    session: Session,
    Path(room_id): Path<String>,
    Json(body): Json<DeleteRequest>,
) -> Response
where
    S: DeleteStore + Clone + Send + Sync + 'static,
    A: AccountStore + Clone + Send + Sync + 'static,
{
    let saved = match state.rooms.load_state(&room_id).await {
        Ok(Some(saved)) => saved,
        Ok(None) => return err(StatusCode::NOT_FOUND, "room_not_found"),
        Err(_) => return err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    };
    let account = match caller::session_account(&state.accounts, &session).await {
        Ok(account) => account,
        Err(_) => return err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    };
    let actor: Caller = match account {
        Some(row) => caller::account_caller(&row),
        None => match (&body.user_id, &body.user_secret) {
            (Some(id), Some(secret)) if !id.trim().is_empty() && !secret.is_empty() => {
                Caller::Anonymous {
                    user_id: id.clone(),
                    user_secret: secret.clone(),
                }
            }
            _ => return err(StatusCode::FORBIDDEN, "forbidden"),
        },
    };
    let owner = match delete::check_owner(&state.rooms, &saved, &actor).await {
        Ok(owner) => owner,
        Err(_) => return err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    };
    if !owner && !delete::is_site_admin(&actor) {
        return err(StatusCode::FORBIDDEN, "forbidden");
    }
    if !delete::confirm_matches(&saved, &body.confirm) {
        return err(StatusCode::BAD_REQUEST, "confirm_mismatch");
    }
    match delete::delete_room(&state.rooms, &room_id, &actor).await {
        Ok(_) => {
            // Same fan-out as the WS `room:delete` path: member sockets get
            // `room:deleted` and the transport closes them.
            if let Some(ws) = &state.ws {
                ws.fanout()
                    .publish(FanoutEvent::room(&room_id, room_deleted_event(&room_id)));
                ws.registry().remove_room(&room_id).await;
            }
            StatusCode::NO_CONTENT.into_response()
        }
        Err(DeleteError::NotFound) => err(StatusCode::NOT_FOUND, "room_not_found"),
        Err(DeleteError::Forbidden) => err(StatusCode::FORBIDDEN, "forbidden"),
        Err(DeleteError::Store(_)) => err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    }
}

/// Route for `DELETE /api/rooms/{id}`. Mounted under the session layer.
pub fn router<S, A>(state: RoomsState<S, A>) -> Router
where
    S: DeleteStore + Clone + Send + Sync + 'static,
    A: AccountStore + Clone + Send + Sync + 'static,
{
    Router::new()
        .route("/api/rooms/{id}", delete(delete_room_handler::<S, A>))
        .with_state(state)
}

#[cfg(test)]
mod tests;
