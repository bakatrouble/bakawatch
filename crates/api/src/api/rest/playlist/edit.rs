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

use super::super::playlist_store::PlaylistStore;
use super::super::schema::playlist::{MoveRequest, PlaylistAuthBody, RenameRequest};
use super::{
    PlaylistState, RestError, ctx, decode_body, error_response, finish_resolve, load_and_authorize,
    playlist_response, save_and_fanout,
};
use bakasync_store::AccountRepo;
use bakasync_ws::realtime::playlist_cmd::{remove, rename, reorder, retry_reset};
use bakasync_ws::realtime::state::now_ms;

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
    let (mut saved, access) = match load_and_authorize(
        &state.rooms,
        &state.accounts,
        &session,
        &room_id,
        req.identity.user_id.as_deref(),
        req.identity.user_secret.as_deref(),
    )
    .await
    {
        Ok(ok) => ok,
        Err(error) => return error_response(error),
    };
    let now = now_ms();
    if let Err(error) = rename(
        &mut saved,
        &item_id,
        &req.name,
        &ctx(&access, now, &state.serve),
    ) {
        return error_response(RestError::from(&error));
    }
    if let Err(error) = save_and_fanout(
        &state.rooms,
        &state.ws,
        state.serve.youtube_iframe_default,
        &saved,
    )
    .await
    {
        return error_response(error);
    }
    (StatusCode::OK, Json(playlist_response(&saved))).into_response()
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
    let (mut saved, access) = match load_and_authorize(
        &state.rooms,
        &state.accounts,
        &session,
        &room_id,
        req.identity.user_id.as_deref(),
        req.identity.user_secret.as_deref(),
    )
    .await
    {
        Ok(ok) => ok,
        Err(error) => return error_response(error),
    };
    let now = now_ms();
    if let Err(error) = remove(&mut saved, &item_id, &ctx(&access, now, &state.serve)) {
        return error_response(RestError::from(&error));
    }
    if let Err(error) = save_and_fanout(
        &state.rooms,
        &state.ws,
        state.serve.youtube_iframe_default,
        &saved,
    )
    .await
    {
        return error_response(error);
    }
    (StatusCode::OK, Json(playlist_response(&saved))).into_response()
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
    let (mut saved, access) = match load_and_authorize(
        &state.rooms,
        &state.accounts,
        &session,
        &room_id,
        req.identity.user_id.as_deref(),
        req.identity.user_secret.as_deref(),
    )
    .await
    {
        Ok(ok) => ok,
        Err(error) => return error_response(error),
    };
    let now = now_ms();
    if let Err(error) = retry_reset(&mut saved, &item_id, &ctx(&access, now, &state.serve)) {
        return error_response(RestError::from(&error));
    }
    let (url, name) = saved
        .playlist
        .iter()
        .find(|item| item.id == item_id)
        .map(|item| (item.source_url.clone(), Some(item.name.clone())))
        .unwrap_or_default();
    if let Err(error) = save_and_fanout(
        &state.rooms,
        &state.ws,
        state.serve.youtube_iframe_default,
        &saved,
    )
    .await
    {
        return error_response(error);
    }
    if let Err(error) = finish_resolve(
        &state.rooms,
        &state.ws,
        &state.serve,
        &mut saved,
        access.caller.user_id(),
        &item_id,
        &url,
        name.as_deref(),
    )
    .await
    {
        return error_response(error);
    }
    (StatusCode::OK, Json(playlist_response(&saved))).into_response()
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
    let (mut saved, access) = match load_and_authorize(
        &state.rooms,
        &state.accounts,
        &session,
        &room_id,
        req.identity.user_id.as_deref(),
        req.identity.user_secret.as_deref(),
    )
    .await
    {
        Ok(ok) => ok,
        Err(error) => return error_response(error),
    };
    let from = match saved.playlist.iter().position(|item| item.id == item_id) {
        Some(index) => index,
        None => return error_response(RestError::ItemNotFound),
    };
    let to = match usize::try_from(req.to_index) {
        Ok(to) => to,
        Err(_) => return error_response(RestError::InvalidPayload),
    };
    let now = now_ms();
    if let Err(error) = reorder(&mut saved, from, to, &ctx(&access, now, &state.serve)) {
        return error_response(RestError::from(&error));
    }
    if let Err(error) = save_and_fanout(
        &state.rooms,
        &state.ws,
        state.serve.youtube_iframe_default,
        &saved,
    )
    .await
    {
        return error_response(error);
    }
    (StatusCode::OK, Json(playlist_response(&saved))).into_response()
}
