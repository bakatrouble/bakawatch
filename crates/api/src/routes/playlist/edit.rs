//! Playlist item edits over REST: rename, remove, retry, and move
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
use serde_json::Value;
use tower_sessions::Session;

use super::{PlaylistState, decode_body, error_response, playlist_response};
use crate::routes::playlist_access::session_actor;
use crate::schema::playlist::{MoveRequest, PlaylistAuthBody, RenameRequest};
use bakasync_domain::accounts::AccountRepo;
use bakasync_domain::state::now_ms;
use bakasync_realtime::playlist_cmd::{PlaylistCmdError, remove, rename, reorder, retry_reset};
use bakasync_realtime::playlist_rest::{
    FollowUp, PlaylistStore, RestIdentity, RestMutation, mutate,
};
use bakasync_ws::WsState;

/// Rename a playlist item by id (blank names rejected).
/// @route PATCH /api/rooms/{id}/playlist/items/{itemId}
/// @tag Rooms
/// @scope http
/// @security sessionCookie
/// @path-param id: String "Room slug"
/// @path-param itemId: String "Playlist item id"
/// @body $RenameRequest "New display name plus the anonymous identity pair when there is no session"
/// @return 200: $PlaylistStateResponse "The updated playlist state"
/// @return 400: $ProblemBody application/problem+json "invalid_payload"
/// @return 403: $ProblemBody application/problem+json "unauthorized"
/// @return 404: $ProblemBody application/problem+json "Unknown room or item"
/// @return 500: $ProblemBody application/problem+json "Store failure"
pub async fn rename_handler<S, A>(
    State(state): State<PlaylistState<S, A>>,
    session: Session,
    Path((room_id, item_id)): Path<(String, String)>,
    body: Option<Json<Value>>,
) -> Response
where
    S: PlaylistStore + Clone + Send + Sync + 'static,
    A: AccountRepo + Clone + Send + Sync + 'static,
{
    let req: RenameRequest = match decode_body(body) {
        Ok(req) => req,
        Err(error) => return error_response(error),
    };
    let engine = crate::ws_config::ws_config_from_serve(&state.serve);
    let mutation = RestMutation {
        hub: state.ws.as_ref().map(WsState::hub),
        serve: &engine,
        session_actor: session_actor(&state.accounts, &session),
    };
    let identity = RestIdentity {
        user_id: req.identity.user_id.as_deref(),
        user_secret: req.identity.user_secret.as_deref(),
    };
    let result = mutate(
        &state.rooms,
        mutation,
        &room_id,
        identity,
        now_ms(),
        |room, ctx, _| rename(room, &item_id, &req.name, ctx).map(|()| ((), None)),
    )
    .await;
    match result {
        Ok(done) => (StatusCode::OK, Json(playlist_response(&done.state))).into_response(),
        Err(error) => error_response(error),
    }
}

/// Remove a playlist item by id, keeping `currentIndex` valid.
/// @route DELETE /api/rooms/{id}/playlist/items/{itemId}
/// @tag Rooms
/// @scope http
/// @security sessionCookie
/// @path-param id: String "Room slug"
/// @path-param itemId: String "Playlist item id"
/// @body $PlaylistAuthBody "The anonymous identity pair when there is no session"
/// @return 200: $PlaylistStateResponse "The updated playlist state"
/// @return 400: $ProblemBody application/problem+json "invalid_payload"
/// @return 403: $ProblemBody application/problem+json "unauthorized"
/// @return 404: $ProblemBody application/problem+json "Unknown room or item"
/// @return 500: $ProblemBody application/problem+json "Store failure"
pub async fn remove_handler<S, A>(
    State(state): State<PlaylistState<S, A>>,
    session: Session,
    Path((room_id, item_id)): Path<(String, String)>,
    body: Option<Json<Value>>,
) -> Response
where
    S: PlaylistStore + Clone + Send + Sync + 'static,
    A: AccountRepo + Clone + Send + Sync + 'static,
{
    let req: PlaylistAuthBody = match decode_body(body) {
        Ok(req) => req,
        Err(error) => return error_response(error),
    };
    let engine = crate::ws_config::ws_config_from_serve(&state.serve);
    let mutation = RestMutation {
        hub: state.ws.as_ref().map(WsState::hub),
        serve: &engine,
        session_actor: session_actor(&state.accounts, &session),
    };
    let identity = RestIdentity {
        user_id: req.identity.user_id.as_deref(),
        user_secret: req.identity.user_secret.as_deref(),
    };
    let result = mutate(
        &state.rooms,
        mutation,
        &room_id,
        identity,
        now_ms(),
        |room, ctx, _| remove(room, &item_id, ctx).map(|()| ((), None)),
    )
    .await;
    match result {
        Ok(done) => (StatusCode::OK, Json(playlist_response(&done.state))).into_response(),
        Err(error) => error_response(error),
    }
}

/// Reset an item to `resolving` so the resolver runs again.
/// @route POST /api/rooms/{id}/playlist/items/{itemId}/retry
/// @tag Rooms
/// @scope http
/// @security sessionCookie
/// @path-param id: String "Room slug"
/// @path-param itemId: String "Playlist item id"
/// @body $PlaylistAuthBody "The anonymous identity pair when there is no session"
/// @return 200: $PlaylistStateResponse "The updated playlist state"
/// @return 400: $ProblemBody application/problem+json "invalid_payload"
/// @return 403: $ProblemBody application/problem+json "unauthorized"
/// @return 404: $ProblemBody application/problem+json "Unknown room or item"
/// @return 500: $ProblemBody application/problem+json "Store failure"
pub async fn retry_handler<S, A>(
    State(state): State<PlaylistState<S, A>>,
    session: Session,
    Path((room_id, item_id)): Path<(String, String)>,
    body: Option<Json<Value>>,
) -> Response
where
    S: PlaylistStore + Clone + Send + Sync + 'static,
    A: AccountRepo + Clone + Send + Sync + 'static,
{
    let req: PlaylistAuthBody = match decode_body(body) {
        Ok(req) => req,
        Err(error) => return error_response(error),
    };
    let engine = crate::ws_config::ws_config_from_serve(&state.serve);
    let mutation = RestMutation {
        hub: state.ws.as_ref().map(WsState::hub),
        serve: &engine,
        session_actor: session_actor(&state.accounts, &session),
    };
    let identity = RestIdentity {
        user_id: req.identity.user_id.as_deref(),
        user_secret: req.identity.user_secret.as_deref(),
    };
    let result = mutate(
        &state.rooms,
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
    )
    .await;
    match result {
        Ok(done) => (StatusCode::OK, Json(playlist_response(&done.state))).into_response(),
        Err(error) => error_response(error),
    }
}

/// Move an item within the playlist by id.
/// @route POST /api/rooms/{id}/playlist/items/{itemId}/move
/// @tag Rooms
/// @scope http
/// @security sessionCookie
/// @path-param id: String "Room slug"
/// @path-param itemId: String "Playlist item id"
/// @body $MoveRequest "Destination index plus the anonymous identity pair when there is no session"
/// @return 200: $PlaylistStateResponse "The updated playlist state"
/// @return 400: $ProblemBody application/problem+json "invalid_payload"
/// @return 403: $ProblemBody application/problem+json "unauthorized"
/// @return 404: $ProblemBody application/problem+json "Unknown room or item"
/// @return 500: $ProblemBody application/problem+json "Store failure"
pub async fn move_handler<S, A>(
    State(state): State<PlaylistState<S, A>>,
    session: Session,
    Path((room_id, item_id)): Path<(String, String)>,
    body: Option<Json<Value>>,
) -> Response
where
    S: PlaylistStore + Clone + Send + Sync + 'static,
    A: AccountRepo + Clone + Send + Sync + 'static,
{
    let req: MoveRequest = match decode_body(body) {
        Ok(req) => req,
        Err(error) => return error_response(error),
    };
    let engine = crate::ws_config::ws_config_from_serve(&state.serve);
    let mutation = RestMutation {
        hub: state.ws.as_ref().map(WsState::hub),
        serve: &engine,
        session_actor: session_actor(&state.accounts, &session),
    };
    let identity = RestIdentity {
        user_id: req.identity.user_id.as_deref(),
        user_secret: req.identity.user_secret.as_deref(),
    };
    let result = mutate(
        &state.rooms,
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
    )
    .await;
    match result {
        Ok(done) => (StatusCode::OK, Json(playlist_response(&done.state))).into_response(),
        Err(error) => error_response(error),
    }
}
