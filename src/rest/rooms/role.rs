//! `PUT /api/rooms/{id}/participants/{userId}/role`: one participant's
//! room role in one REST call (`PLAN.md` §2.4).
//!
//! Body is a [`ParticipantRoleRequest`](crate::rest::schema::rooms::ParticipantRoleRequest)
//! JSON object with the new `role` (`moderator` or `guest`; `owner` is
//! rejected as `invalid_payload`, like the default-role rule). This replaces
//! the WS `participant:role:update` message; that message type no longer
//! exists.
//!
//! Authorization matches the WS rules exactly: owner only. The owner that is
//! itself the target is rejected (`cannot_change_owner`); a target that is
//! not a participant is rejected (`target_not_in_room`); a bad role value is
//! rejected (`invalid_payload`). Identity comes from the same source as
//! `DELETE /api/rooms/{id}`: the session account, or the anonymous
//! `userId + userSecret` pair in the body (verified against the stored
//! identity hash before any role decision, like the room-settings path).
//!
//! Success persists the new role on the participant entry, fans out
//! `room:snapshot` plus `room:admission:changed` to the room's sockets, and
//! answers `200` with the snapshot payload.

use axum::{
    Json,
    body::Bytes,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use tower_sessions::Session;

use super::RoomsState;
use crate::auth::caller;
use crate::http_problem::problem_response;
use crate::realtime::admission::Caller;
use crate::realtime::delete::check_owner;
use crate::realtime::delete_store::DeleteStore;
use crate::realtime::state::{Role, now_ms};
use crate::realtime::store::SaveRoomState;
use crate::realtime::{ParticipantRoleError, set_participant_role};
use crate::rest::schema::rooms::ParticipantRoleRequest;
use crate::storage::{AccountRepo, RoomRegistry};
use crate::ws::schema::s2c::snapshot_payload;

/// Why `PUT .../role` refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RoleError {
    /// Bad JSON shape, blank target, or `owner` as the new role.
    InvalidPayload,
    /// No session and no anonymous pair to identify the caller.
    Forbidden,
    /// Bad anonymous secret, or a caller that is not the owner.
    Unauthorized,
    /// Unknown room.
    RoomNotFound,
    /// The target is not a participant of the room.
    TargetNotInRoom,
    /// The target is the room owner itself.
    CannotChangeOwner,
    /// The store failed.
    Internal,
}

fn err(status: StatusCode, code: &str) -> Response {
    problem_response(status, code, None)
}

impl RoleError {
    fn response(self) -> Response {
        match self {
            Self::InvalidPayload => err(StatusCode::BAD_REQUEST, "invalid_payload"),
            Self::Forbidden => err(StatusCode::FORBIDDEN, "forbidden"),
            Self::Unauthorized => err(StatusCode::FORBIDDEN, "unauthorized"),
            Self::RoomNotFound => err(StatusCode::NOT_FOUND, "room_not_found"),
            Self::TargetNotInRoom => err(StatusCode::NOT_FOUND, "target_not_in_room"),
            Self::CannotChangeOwner => err(StatusCode::BAD_REQUEST, "cannot_change_owner"),
            Self::Internal => err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
        }
    }
}

/// Change one participant's role.
/// Owner only; the owner's own entry cannot change. Anonymous callers pass
/// their browser-kept pair in the body, verified before any role decision.
/// @route PUT /api/rooms/{id}/participants/{userId}/role
/// @tag Rooms
/// @scope http
/// @security sessionCookie
/// @path-param id: String "Room slug"
/// @path-param userId: String "Participant whose role changes"
/// @body $ParticipantRoleRequest "New role plus the anonymous pair when there is no session"
/// @return 200: $RoomSnapshotPayload "Updated room state"
/// @return 400: $ProblemBody application/problem+json "Bad JSON shape, blank target, owner as the new role, or the owner's own entry"
/// @return 403: $ProblemBody application/problem+json "Missing identity, or a caller that is not the owner"
/// @return 404: $ProblemBody application/problem+json "Unknown room or unknown participant"
/// @return 500: $ProblemBody application/problem+json "Store failure"
pub async fn update_participant_role<S, A>(
    State(state): State<RoomsState<S, A>>,
    session: Session,
    Path((room_id, target_id)): Path<(String, String)>,
    body: Bytes,
) -> Response
where
    S: DeleteStore + RoomRegistry + SaveRoomState + Clone + Send + Sync + 'static,
    A: AccountRepo + RoomRegistry + Clone + Send + Sync + 'static,
{
    // A body that is not a JSON role object is `invalid_payload`, like the
    // old WS shape violation (unknown role strings and missing roles fail
    // the same way).
    let request: ParticipantRoleRequest = match serde_json::from_slice(body.as_ref()) {
        Ok(request) => request,
        Err(_) => return RoleError::InvalidPayload.response(),
    };
    // SYNC-186: the registry (SQL) is canonical for slug lookups; fall back
    // to the room store for test backends that seed only it.
    let saved = match state.accounts.find_room(&room_id).await {
        Ok(Some(saved)) => saved,
        Ok(None) => match state.rooms.find_room(&room_id).await {
            Ok(Some(saved)) => saved,
            Ok(None) => return RoleError::RoomNotFound.response(),
            Err(_) => return RoleError::Internal.response(),
        },
        Err(_) => return RoleError::Internal.response(),
    };
    // Same identity source as `DELETE /api/rooms/{id}`: the session
    // account, or the anonymous pair in the body. No identity at all is
    // `forbidden`, like the delete path.
    let account = match caller::session_account(&state.accounts, &session).await {
        Ok(account) => account,
        Err(_) => return RoleError::Internal.response(),
    };
    let actor: Caller = match account {
        Some(row) => caller::account_caller(&row),
        None => match (&request.user_id, &request.user_secret) {
            (Some(id), Some(secret)) if !id.trim().is_empty() && !secret.is_empty() => {
                Caller::Anonymous {
                    user_id: id.clone(),
                    user_secret: secret.clone(),
                }
            }
            _ => return RoleError::Forbidden.response(),
        },
    };
    // Anonymous callers prove the pair against the stored hash before any
    // role decision is trusted: without this, anyone knowing a public
    // participant id could send any secret and inherit its role. A mismatch
    // is `unauthorized`, like the playlist and room-settings REST paths.
    if let Caller::Anonymous {
        user_id,
        user_secret,
    } = &actor
    {
        let verified = match state
            .rooms
            .identity_matches(&saved.id, user_id, user_secret)
            .await
        {
            Ok(verified) => verified,
            Err(_) => return RoleError::Internal.response(),
        };
        if !verified {
            return RoleError::Unauthorized.response();
        }
    }
    // Owner only, like the old WS gate: the secret check for anonymous
    // owners reuses the delete seam.
    let owner = match check_owner(&state.rooms, &saved, &actor).await {
        Ok(owner) => owner,
        Err(_) => return RoleError::Internal.response(),
    };
    if !owner {
        return RoleError::Unauthorized.response();
    }
    // Only `moderator` and `guest` may be assigned; `owner` never moves by
    // role edit (ownership moves only via transfer).
    if request.role == Role::Owner {
        return RoleError::InvalidPayload.response();
    }
    let target = target_id.trim();
    if target.is_empty() {
        return RoleError::InvalidPayload.response();
    }
    let mut next = saved.clone();
    if let Err(error) = set_participant_role(&mut next, target, request.role, now_ms()) {
        return match error {
            ParticipantRoleError::UnknownParticipant => RoleError::TargetNotInRoom.response(),
            ParticipantRoleError::CannotChangeOwner => RoleError::CannotChangeOwner.response(),
        };
    }
    if state.rooms.save_room_state(&next).await.is_err() {
        return RoleError::Internal.response();
    }
    super::settings::publish_changed(state.ws.as_ref(), &room_id, &next);
    let youtube_default = state
        .ws
        .as_ref()
        .map(|ws| ws.serve_config().youtube_iframe_default)
        .unwrap_or(false);
    (
        StatusCode::OK,
        Json(snapshot_payload(&next, youtube_default)),
    )
        .into_response()
}
