//! `DELETE /api/rooms/{id}`: room deletion.
//!
//! Body `{confirm: "<slug>", userId?, userSecret?}`: `confirm` must equal
//! the room slug exactly. The caller is the owner — the session account, or
//! the anonymous `userId + userSecret` pair for anonymous-owned rooms —
//! or a site admin. Wrong confirm is `400 confirm_mismatch`, neither owner
//! nor admin is `403 forbidden`, unknown room is `404 room_not_found`, and
//! success is `204` with no body. Admin deletions of someone else's room
//! append an audit entry (see [`bakawatch_realtime::room::lifecycle::delete`]).
//!
//! Room settings live next door at `PATCH /api/rooms/{id}/settings` (see
//! [`settings`]).

pub mod create;
pub mod my_rooms;
pub mod playlist;

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{delete, patch, post, put},
};
use tower_sessions::Session;

use crate::routes::transport::problem::problem_response;
use bakawatch_auth::caller;
use bakawatch_realtime::hub::RoomHub;
use bakawatch_realtime::room::lifecycle::delete::request::{
    DeleteAttempt, RequestError, request_delete,
};
use bakawatch_schema::http::DeleteRequest;
use bakawatch_schema::room::caller::Caller;
use bakawatch_store::Store;

pub mod kick;
pub mod role;
pub mod settings;
pub mod settings_patch;

/// Shared handler state: the connected store and the live socket handles.
#[derive(Debug, Clone)]
pub struct RoomsState {
    /// The store: rooms, live room record, accounts, and the audit log.
    pub store: Store,
    /// Live socket handles (fan-out + registry). `None` when the server runs
    /// without WS state: deletion still removes the room but no socket is
    /// notified. Production always sets this, so connected sockets receive
    /// `room:deleted` and close no matter which surface deleted the room.
    pub hub: Option<RoomHub>,
}

impl RoomsState {
    /// Handler state over the connected store.
    #[must_use]
    pub fn new(store: Store) -> Self {
        Self { store, hub: None }
    }

    /// Attach the live socket handles so deletion notifies member sockets.
    #[must_use]
    pub fn with_hub(mut self, hub: RoomHub) -> Self {
        self.hub = Some(hub);
        self
    }
}

fn err(status: StatusCode, code: &str) -> Response {
    problem_response(status, code, None)
}

/// Delete a room.
/// Auth (403) is checked before confirm (400): a non-owner always gets 403
/// regardless of the confirm value. Anonymous owners authenticate with
/// their browser-kept pair in the body.
/// @route DELETE /api/rooms/{id}
/// @tag Rooms
/// @scope http
/// @security sessionCookie
/// @security none
/// @path-param id: String "Room slug"
/// @body $DeleteRequest "Confirm plus the anonymous owner pair when there is no session"
/// @return 204: "Room deleted"
/// @return 400: $ProblemBody application/problem+json "Confirm does not match the slug"
/// @return 403: $ProblemBody application/problem+json "Neither owner nor admin"
/// @return 404: $ProblemBody application/problem+json "Unknown room"
/// @return 500: $ProblemBody application/problem+json "Store failure"
pub async fn delete_room_handler(
    State(state): State<RoomsState>,
    session: Session,
    Path(room_id): Path<String>,
    Json(body): Json<DeleteRequest>,
) -> Response {
    let session_actor = async {
        caller::session_account(&state.store, &session)
            .await
            .map(|account| account.as_ref().map(Caller::from))
            .map_err(|_| ())
    };
    let anonymous = match (&body.identity.user_id, &body.identity.user_secret) {
        (Some(id), Some(secret)) => Some((id.as_str(), secret.as_str())),
        _ => None,
    };
    let attempt = DeleteAttempt {
        room_id: &room_id,
        confirm: &body.confirm,
        session_actor,
        anonymous,
    };
    let hub = state.hub.as_ref();
    match request_delete(&state.store, hub, attempt).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(RequestError::NotFound) => err(StatusCode::NOT_FOUND, "room_not_found"),
        Err(RequestError::Forbidden) => err(StatusCode::FORBIDDEN, "forbidden"),
        Err(RequestError::ConfirmMismatch) => err(StatusCode::BAD_REQUEST, "confirm_mismatch"),
        Err(RequestError::Internal) => err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    }
}

/// Route for `DELETE /api/rooms/{id}`, `PATCH /api/rooms/{id}/settings`,
/// `PUT /api/rooms/{id}/participants/{userId}/role`, and
/// `POST /api/rooms/{id}/participants/{userId}/kick`.
/// Mounted under the session layer.
pub fn router(state: RoomsState) -> Router {
    Router::new()
        .route("/rooms/{id}", delete(delete_room_handler))
        .route("/rooms/{id}/settings", patch(settings::patch_room_settings))
        .route(
            "/rooms/{id}/participants/{userId}/role",
            put(role::update_participant_role),
        )
        .route(
            "/rooms/{id}/participants/{userId}/kick",
            post(kick::kick_participant),
        )
        .with_state(state)
}
