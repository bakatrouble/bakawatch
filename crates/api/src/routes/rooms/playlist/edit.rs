//! Playlist item edits over REST: remove, retry, and move
//! (`PATCH/DELETE/POST /api/rooms/{id}/playlist/items/...`).
//!
//! Split from the parent [`playlist`](super) module to keep files under the
//! 400-line cap. Shared state, errors, and persistence helpers live there.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use tower_sessions::Session;

use bakawatch_schema::http::PlaylistStateResponse;

use super::{PlaylistState, error_response};
use crate::routes::rooms::playlist::access::session_actor;
use bakawatch_realtime::playlist::cmd::{PlaylistCmdError, remove, reorder, retry_reset};
use bakawatch_realtime::playlist::rest::mutation::{FollowUp, RestIdentity, RestMutation, mutate};
use bakawatch_schema::http::{AnonymousIdentity, MoveRequest, PlaylistAuthBody};
use bakawatch_schema::room::rules::state::now_ms;

/// The anonymous pair of an optional auth body. A session caller sends no
/// body, so a missing body carries no pair (the session decides).
fn optional_identity(body: Option<Json<PlaylistAuthBody>>) -> AnonymousIdentity {
    body.map_or_default(|Json(auth)| auth.identity)
}

/// Remove a playlist item by id. Removing the head hands playback to the next
/// item.
/// @route DELETE /api/rooms/{id}/playlist/items/{itemId}
/// @tag Rooms
/// @scope http
/// @security sessionCookie
/// @security none
/// @path-param id: String "Room slug"
/// @path-param itemId: String "Playlist item id"
/// @body $PlaylistAuthBody "The anonymous identity pair when there is no session"
/// @return 200: $PlaylistStateResponse "The updated playlist state"
/// @return 400: $ProblemBody application/problem+json "invalid_payload"
/// @return 403: $ProblemBody application/problem+json "unauthorized"
/// @return 404: $ProblemBody application/problem+json "Unknown room or item"
/// @return 500: $ProblemBody application/problem+json "Store failure"
pub async fn remove_handler(
    State(state): State<PlaylistState>,
    session: Session,
    Path((room_id, item_id)): Path<(String, String)>,
    body: Option<Json<PlaylistAuthBody>>,
) -> Response {
    let anonymous = optional_identity(body);
    let engine = state.ws_config.clone();
    let mutation = RestMutation {
        hub: state.hub.as_ref(),
        serve: &engine,
        session_actor: session_actor(&state.store, &session),
    };
    let identity = RestIdentity {
        user_id: anonymous.user_id.as_deref(),
        user_secret: anonymous.user_secret.as_deref(),
    };
    let result = Box::pin(mutate(
        &state.store,
        mutation,
        &room_id,
        identity,
        now_ms(),
        |room, ctx, _| remove(room, &item_id, ctx).map(|()| ((), None)),
    ))
    .await;
    match result {
        Ok(done) => (
            StatusCode::OK,
            Json(PlaylistStateResponse::from(&done.state)),
        )
            .into_response(),
        Err(error) => error_response(error),
    }
}

/// Reset an item to `resolving` so the resolver runs again.
/// @route POST /api/rooms/{id}/playlist/items/{itemId}/retry
/// @tag Rooms
/// @scope http
/// @security sessionCookie
/// @security none
/// @path-param id: String "Room slug"
/// @path-param itemId: String "Playlist item id"
/// @body $PlaylistAuthBody "The anonymous identity pair when there is no session"
/// @return 200: $PlaylistStateResponse "The updated playlist state"
/// @return 400: $ProblemBody application/problem+json "invalid_payload"
/// @return 403: $ProblemBody application/problem+json "unauthorized"
/// @return 404: $ProblemBody application/problem+json "Unknown room or item"
/// @return 500: $ProblemBody application/problem+json "Store failure"
pub async fn retry_handler(
    State(state): State<PlaylistState>,
    session: Session,
    Path((room_id, item_id)): Path<(String, String)>,
    body: Option<Json<PlaylistAuthBody>>,
) -> Response {
    let anonymous = optional_identity(body);
    let engine = state.ws_config.clone();
    let mutation = RestMutation {
        hub: state.hub.as_ref(),
        serve: &engine,
        session_actor: session_actor(&state.store, &session),
    };
    let identity = RestIdentity {
        user_id: anonymous.user_id.as_deref(),
        user_secret: anonymous.user_secret.as_deref(),
    };
    let result = Box::pin(mutate(
        &state.store,
        mutation,
        &room_id,
        identity,
        now_ms(),
        |room, ctx, _| {
            retry_reset(room, &item_id, ctx)?;
            let (url, name) = match room.playlist.iter().find(|item| item.id == item_id) {
                Some(item) => (item.source_url.clone(), Some(item.name.clone())),
                None => (String::new(), None),
            };
            Ok((
                (),
                Some(FollowUp {
                    item_id: item_id.clone(),
                    url,
                    name,
                }),
            ))
        },
    ))
    .await;
    match result {
        Ok(done) => (
            StatusCode::OK,
            Json(PlaylistStateResponse::from(&done.state)),
        )
            .into_response(),
        Err(error) => error_response(error),
    }
}

/// Move an item within the playlist by id.
/// @route POST /api/rooms/{id}/playlist/items/{itemId}/move
/// @tag Rooms
/// @scope http
/// @security sessionCookie
/// @security none
/// @path-param id: String "Room slug"
/// @path-param itemId: String "Playlist item id"
/// @body $MoveRequest "Destination index plus the anonymous identity pair when there is no session"
/// @return 200: $PlaylistStateResponse "The updated playlist state"
/// @return 400: $ProblemBody application/problem+json "invalid_payload"
/// @return 403: $ProblemBody application/problem+json "unauthorized"
/// @return 404: $ProblemBody application/problem+json "Unknown room or item"
/// @return 500: $ProblemBody application/problem+json "Store failure"
pub async fn move_handler(
    State(state): State<PlaylistState>,
    session: Session,
    Path((room_id, item_id)): Path<(String, String)>,
    Json(req): Json<MoveRequest>,
) -> Response {
    let engine = state.ws_config.clone();
    let mutation = RestMutation {
        hub: state.hub.as_ref(),
        serve: &engine,
        session_actor: session_actor(&state.store, &session),
    };
    let identity = RestIdentity {
        user_id: req.identity.user_id.as_deref(),
        user_secret: req.identity.user_secret.as_deref(),
    };
    let result = Box::pin(mutate(
        &state.store,
        mutation,
        &room_id,
        identity,
        now_ms(),
        |room, ctx, _| {
            let from = room
                .playlist
                .iter()
                .position(|item| item.id == item_id)
                .ok_or(PlaylistCmdError::NotFound)?;
            let to = usize::try_from(req.to_index).map_err(|_| PlaylistCmdError::BadPayload)?;
            reorder(room, from, to, ctx)?;
            Ok(((), None))
        },
    ))
    .await;
    match result {
        Ok(done) => (
            StatusCode::OK,
            Json(PlaylistStateResponse::from(&done.state)),
        )
            .into_response(),
        Err(error) => error_response(error),
    }
}
