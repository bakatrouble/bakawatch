//! `POST /api/rooms/{id}/participants/{userId}/kick`: remove one participant
//! from the room.
//!
//! The owner may kick anyone but themself; a moderator may kick guests only.
//! Identity comes from the same source as the role change: the session
//! account, or the anonymous `userId + userSecret` pair in the body (verified
//! against the stored identity hash). The body may be empty for a logged-in
//! caller.
//!
//! Success removes the participant row, logs `participant.kick`, fans out
//! `room:kicked` to the target's sockets (they leave the room), and answers
//! `200` with the snapshot payload.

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
use bakawatch_realtime::room::participant_kick::{KickAttempt, KickRefusal, apply_kick};
use bakawatch_schema::http::ParticipantKickRequest;
use bakawatch_schema::shared::room::snapshot::snapshot_payload;

fn err(status: StatusCode, code: &str) -> Response {
    problem_response(status, code, None)
}

/// The HTTP response for a refused or failed kick.
fn refusal_response(refusal: KickRefusal) -> Response {
    match refusal {
        KickRefusal::Forbidden => err(StatusCode::FORBIDDEN, "forbidden"),
        KickRefusal::Unauthorized => err(StatusCode::FORBIDDEN, "unauthorized"),
        KickRefusal::RoomNotFound => err(StatusCode::NOT_FOUND, "room_not_found"),
        KickRefusal::TargetNotInRoom => err(StatusCode::NOT_FOUND, "target_not_in_room"),
        KickRefusal::CannotKickSelf => err(StatusCode::BAD_REQUEST, "cannot_kick_self"),
        KickRefusal::Internal => err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    }
}

/// Remove one participant from the room.
/// Owner may kick anyone but themself; a moderator may kick guests only.
/// The removed user's sockets get `room:kicked` and leave the room; they may
/// rejoin at once.
/// @route POST /api/rooms/{id}/participants/{userId}/kick
/// @tag Rooms
/// @scope http
/// @security sessionCookie
/// @security none
/// @path-param id: String "Room slug"
/// @path-param userId: String "Participant to remove"
/// @body optional $ParticipantKickRequest "Anonymous caller pair when there is no session; may be empty"
/// @return 200: $RoomSnapshotPayload "Updated room state without the removed participant"
/// @return 400: $ProblemBody application/problem+json "Bad JSON shape, or the caller's own entry"
/// @return 403: $ProblemBody application/problem+json "Missing identity, or a caller that may not kick this participant"
/// @return 404: $ProblemBody application/problem+json "Unknown room or unknown participant"
/// @return 500: $ProblemBody application/problem+json "Store failure"
pub async fn kick_participant(
    State(state): State<RoomsState>,
    session: Session,
    Path((room_id, target_id)): Path<(String, String)>,
    body: Bytes,
) -> Response {
    let request: ParticipantKickRequest = if body.is_empty() {
        ParticipantKickRequest::default()
    } else {
        match serde_json::from_slice(body.as_ref()) {
            Ok(request) => request,
            Err(_) => return err(StatusCode::BAD_REQUEST, "invalid_payload"),
        }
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
    let attempt = KickAttempt {
        room_id: &room_id,
        target: &target_id,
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
    match Box::pin(apply_kick(&state.store, hub, attempt)).await {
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
