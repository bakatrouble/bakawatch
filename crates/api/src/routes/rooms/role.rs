//! `PUT /api/rooms/{id}/participants/{userId}/role`: one participant's
//! room role in one REST call.
//!
//! Body is a [`ParticipantRoleRequest`](crate::routes::schema::rooms::ParticipantRoleRequest)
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
use crate::routes::http_problem::problem_response;
use bakawatch_auth::caller;
use bakawatch_realtime::config::RealtimeArgs;
use bakawatch_realtime::room::participant_role::{RoleAttempt, RoleRefusal, set_role};
use bakawatch_schema::http::ParticipantRoleRequest;
use bakawatch_schema::shared::room::snapshot::snapshot_payload;

fn err(status: StatusCode, code: &str) -> Response {
    problem_response(status, code, None)
}

/// The HTTP response for a refused or failed role change.
fn refusal_response(refusal: RoleRefusal) -> Response {
    match refusal {
        RoleRefusal::InvalidPayload => err(StatusCode::BAD_REQUEST, "invalid_payload"),
        RoleRefusal::Forbidden => err(StatusCode::FORBIDDEN, "forbidden"),
        RoleRefusal::Unauthorized => err(StatusCode::FORBIDDEN, "unauthorized"),
        RoleRefusal::RoomNotFound => err(StatusCode::NOT_FOUND, "room_not_found"),
        RoleRefusal::TargetNotInRoom => err(StatusCode::NOT_FOUND, "target_not_in_room"),
        RoleRefusal::CannotChangeOwner => err(StatusCode::BAD_REQUEST, "cannot_change_owner"),
        RoleRefusal::Internal => err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    }
}

/// Change one participant's role.
/// Owner only; the owner's own entry cannot change. Anonymous callers pass
/// their browser-kept pair in the body, verified before any role decision.
/// @route PUT /api/rooms/{id}/participants/{userId}/role
/// @tag Rooms
/// @scope http
/// @security sessionCookie
/// @security none
/// @path-param id: String "Room slug"
/// @path-param userId: String "Participant whose role changes"
/// @body $ParticipantRoleRequest "New role plus the anonymous pair when there is no session"
/// @return 200: $RoomSnapshotPayload "Updated room state"
/// @return 400: $ProblemBody application/problem+json "Bad JSON shape, blank target, owner as the new role, or the owner's own entry"
/// @return 403: $ProblemBody application/problem+json "Missing identity, or a caller that is not the owner"
/// @return 404: $ProblemBody application/problem+json "Unknown room or unknown participant"
/// @return 500: $ProblemBody application/problem+json "Store failure"
pub async fn update_participant_role(
    State(state): State<RoomsState>,
    session: Session,
    Path((room_id, target_id)): Path<(String, String)>,
    body: Bytes,
) -> Response {
    // A body that is not a JSON role object is `invalid_payload`
    // (unknown role strings and missing roles fail the same way).
    let request: ParticipantRoleRequest = match serde_json::from_slice(body.as_ref()) {
        Ok(request) => request,
        Err(_) => return refusal_response(RoleRefusal::InvalidPayload),
    };
    let session_actor = async {
        caller::session_account(&state.store, &session)
            .await
            .map(|account| account.as_ref().map(caller::account_caller))
            .map_err(|_| ())
    };
    let anonymous = match (&request.identity.user_id, &request.identity.user_secret) {
        (Some(id), Some(secret)) => Some((id.as_str(), secret.as_str())),
        _ => None,
    };
    let attempt = RoleAttempt {
        room_id: &room_id,
        target: &target_id,
        role: request.role,
        session_actor,
        anonymous,
        action_log_limit: state
            .hub
            .as_ref()
            .map_or(RealtimeArgs::default().room_action_log_limit, |hub| {
                hub.serve_config().room_action_log_limit
            }),
    };
    let hub = state.hub.as_ref();
    match Box::pin(set_role(&state.store, hub, attempt)).await {
        Ok(next) => {
            let youtube_default = state
                .hub
                .as_ref()
                .is_some_and(|hub| hub.serve_config().youtube_iframe_default);
            (
                StatusCode::OK,
                Json(snapshot_payload(
                    &next,
                    youtube_default,
                    bakawatch_store::slugs::is_permanent(&next),
                )),
            )
                .into_response()
        }
        Err(refusal) => refusal_response(refusal),
    }
}
