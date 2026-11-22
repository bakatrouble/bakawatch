//! Playlist additions over REST: queue a remote URL (`POST
//! /api/rooms/{id}/playlist/items`) or a provider-held local file (`POST
//! .../items/local`).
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

use super::{PlaylistState, ctx, decode_body, error_response};
use crate::routes::playlist_access::session_actor;
use crate::schema::playlist::{AddLocalRequest, AddUrlRequest};
use bakasync_domain::accounts::AccountRepo;
use bakasync_domain::state::now_ms;
use bakasync_media::proxy::SystemDns;
use bakasync_realtime::playlist_cmd::add_resolving;
use bakasync_realtime::playlist_live::allowlist;
use bakasync_realtime::playlist_local::{AddLocalParams, add_local, parse_add_local};
use bakasync_realtime::playlist_rest::{
    PlaylistRestError, PlaylistStore, finish_resolve, load_and_authorize, save_and_fanout,
};
use bakasync_ws::WsState;

/// Queue a remote URL.
///
/// SSRF-gated and room-limit enforced through the same reducer the socket
/// ran; the resolver follow-up applies before the response, so the created
/// item already carries its final state.
/// @route POST /api/rooms/{id}/playlist/items
/// @tag Rooms
/// @scope http
/// @security sessionCookie
/// @path-param id: String "Room slug"
/// @body $AddUrlRequest "Remote URL plus the anonymous identity pair when there is no session"
/// @return 201: $PlaylistItem "The created playlist item"
/// @return 400: $ProblemBody application/problem+json "invalid_payload or ssrf_blocked"
/// @return 403: $ProblemBody application/problem+json "unauthorized"
/// @return 404: $ProblemBody application/problem+json "Unknown room or item"
/// @return 409: $ProblemBody application/problem+json "playlist_limit"
/// @return 500: $ProblemBody application/problem+json "Store failure"
pub async fn add_url_handler<S, A>(
    State(state): State<PlaylistState<S, A>>,
    session: Session,
    Path(room_id): Path<String>,
    body: Option<Json<Value>>,
) -> Response
where
    S: PlaylistStore + Clone + Send + Sync + 'static,
    A: AccountRepo + Clone + Send + Sync + 'static,
{
    let req: AddUrlRequest = match decode_body(body) {
        Ok(req) => req,
        Err(error) => return error_response(error),
    };
    let (mut saved, access) = match load_and_authorize(
        &state.rooms,
        session_actor(&state.accounts, &session),
        &room_id,
        req.identity.user_id.as_deref(),
        req.identity.user_secret.as_deref(),
    )
    .await
    {
        Ok(ok) => ok,
        Err(error) => return error_response(error),
    };
    let url = req.url.clone();
    let name = req.name.clone();
    let now = now_ms();
    let item_id = match add_resolving(
        &mut saved,
        &url,
        name.as_deref(),
        &ctx(&access, now, &state.serve),
        &SystemDns,
        &allowlist(&crate::ws_config::ws_config_from_serve(&state.serve)),
    ) {
        Ok(id) => id,
        Err(error) => return error_response(PlaylistRestError::from(&error)),
    };
    if let Err(error) = save_and_fanout(
        &state.rooms,
        state.ws.as_ref().map(WsState::hub),
        state.serve.youtube_iframe_default,
        &saved,
    )
    .await
    {
        return error_response(error);
    }
    if let Err(error) = finish_resolve(
        &state.rooms,
        state.ws.as_ref().map(WsState::hub),
        &crate::ws_config::ws_config_from_serve(&state.serve),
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
    match saved.playlist.iter().find(|item| item.id == item_id) {
        Some(item) => (
            StatusCode::CREATED,
            Json(serde_json::to_value(item).unwrap_or(Value::Null)),
        )
            .into_response(),
        None => error_response(PlaylistRestError::Internal),
    }
}

/// Queue a provider-held local file.
///
/// Validated through the same bounds the socket enforced; the item stays
/// `resolving` until the provider publishes `local-media:ready`.
/// @route POST /api/rooms/{id}/playlist/items/local
/// @tag Rooms
/// @scope http
/// @security sessionCookie
/// @path-param id: String "Room slug"
/// @body $AddLocalRequest "Local media descriptor plus the anonymous identity pair when there is no session"
/// @return 201: $PlaylistItem "The created playlist item"
/// @return 400: $ProblemBody application/problem+json "invalid_payload"
/// @return 403: $ProblemBody application/problem+json "unauthorized"
/// @return 404: $ProblemBody application/problem+json "Unknown room"
/// @return 409: $ProblemBody application/problem+json "playlist_limit"
/// @return 500: $ProblemBody application/problem+json "Store failure"
pub async fn add_local_handler<S, A>(
    State(state): State<PlaylistState<S, A>>,
    session: Session,
    Path(room_id): Path<String>,
    body: Option<Json<Value>>,
) -> Response
where
    S: PlaylistStore + Clone + Send + Sync + 'static,
    A: AccountRepo + Clone + Send + Sync + 'static,
{
    let req: AddLocalRequest = match decode_body(body) {
        Ok(req) => req,
        Err(error) => return error_response(error),
    };
    let (mut saved, access) = match load_and_authorize(
        &state.rooms,
        session_actor(&state.accounts, &session),
        &room_id,
        req.identity.user_id.as_deref(),
        req.identity.user_secret.as_deref(),
    )
    .await
    {
        Ok(ok) => ok,
        Err(error) => return error_response(error),
    };
    let params = AddLocalParams {
        local_media_id: req.local_media_id.clone(),
        name: req.name.clone(),
        mime_type: req.mime_type.clone(),
        size_bytes: req.size_bytes,
        duration_seconds: req.duration_seconds,
    };
    let parsed = match parse_add_local(&params) {
        Ok(parsed) => parsed,
        Err(error) => return error_response(PlaylistRestError::from(&error)),
    };
    let now = now_ms();
    let item_id = match add_local(
        &mut saved,
        &parsed,
        access.caller.user_id(),
        &ctx(&access, now, &state.serve),
    ) {
        Ok(id) => id,
        Err(error) => return error_response(PlaylistRestError::from(&error)),
    };
    if let Err(error) = save_and_fanout(
        &state.rooms,
        state.ws.as_ref().map(WsState::hub),
        state.serve.youtube_iframe_default,
        &saved,
    )
    .await
    {
        return error_response(error);
    }
    match saved.playlist.iter().find(|item| item.id == item_id) {
        Some(item) => (
            StatusCode::CREATED,
            Json(serde_json::to_value(item).unwrap_or(Value::Null)),
        )
            .into_response(),
        None => error_response(PlaylistRestError::Internal),
    }
}
