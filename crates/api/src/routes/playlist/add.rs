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

use super::{PlaylistState, decode_body, error_response};
use crate::routes::playlist_access::session_actor;
use bakawatch_egress::dns::SystemDns;
use bakawatch_media::resolve::jellyfin::normalize_pasted;
use bakawatch_realtime::playlist::cmd::add_resolving;
use bakawatch_realtime::playlist::local::{AddLocalParams, add_local, parse_add_local};
use bakawatch_realtime::playlist::preview_jellyfin::names_collection;
use bakawatch_realtime::playlist::rest::PlaylistRestError;
use bakawatch_realtime::playlist::rest::mutation::{FollowUp, RestIdentity, RestMutation, mutate};
use bakawatch_realtime::resolve::live::allowlist;
use bakawatch_realtime::room::state::now_ms;
use bakawatch_schema::http::{AddLocalRequest, AddUrlRequest};

/// Queue a remote URL.
///
/// SSRF-gated and room-limit enforced through the same reducer the socket
/// ran; the resolver follow-up applies before the response, so the created
/// item already carries its final state.
/// @route POST /api/rooms/{id}/playlist/items
/// @tag Rooms
/// @scope http
/// @security sessionCookie
/// @security none
/// @path-param id: String "Room slug"
/// @body $AddUrlRequest "Remote URL plus the anonymous identity pair when there is no session"
/// @return 201: $PlaylistItem "The created playlist item"
/// @return 400: $ProblemBody application/problem+json "invalid_payload or ssrf_blocked"
/// @return 403: $ProblemBody application/problem+json "unauthorized"
/// @return 404: $ProblemBody application/problem+json "Unknown room or item"
/// @return 409: $ProblemBody application/problem+json "playlist_limit, or playlist_preview_required for a Jellyfin series or season link (preview it instead)"
/// @return 500: $ProblemBody application/problem+json "Store failure"
pub async fn add_url_handler(
    State(state): State<PlaylistState>,
    session: Session,
    Path(room_id): Path<String>,
    body: Option<Json<Value>>,
) -> Response {
    let req: AddUrlRequest = match decode_body(body) {
        Ok(req) => req,
        Err(error) => return error_response(error),
    };
    let engine = state.ws_config.clone();
    let mutation = RestMutation {
        hub: state.hub.as_ref(),
        serve: &engine,
        session_actor: session_actor(&state.store, &session),
    };
    // A Jellyfin link is stored, logged and resolved as its key-free item
    // page link. A keyed link in an unsupported shape is refused here.
    let Ok(url) = normalize_pasted(req.url.trim(), &engine.jellyfin) else {
        return error_response(PlaylistRestError::InvalidPayload);
    };
    // A series or season link imports through the preview (SYNC-247).
    if names_collection(&url, &engine.jellyfin).await {
        return error_response(PlaylistRestError::PreviewRequired);
    }
    let name = req.name.clone();
    let identity = RestIdentity {
        user_id: req.identity.user_id.as_deref(),
        user_secret: req.identity.user_secret.as_deref(),
    };
    let allow = allowlist(&engine);
    let result = Box::pin(mutate(
        &state.store,
        mutation,
        &room_id,
        identity,
        now_ms(),
        |room, ctx, _| {
            let item_id = add_resolving(room, &url, name.as_deref(), ctx, &SystemDns, &allow)?;
            let follow = FollowUp {
                item_id: item_id.clone(),
                url: url.clone(),
                name: name.clone(),
            };
            Ok((item_id, Some(follow)))
        },
    ))
    .await;
    match result {
        Ok(done) => match done
            .state
            .playlist
            .iter()
            .find(|item| item.id == done.value)
        {
            Some(item) => (
                StatusCode::CREATED,
                Json(serde_json::to_value(item).unwrap_or(Value::Null)),
            )
                .into_response(),
            None => error_response(PlaylistRestError::Internal),
        },
        Err(error) => error_response(error),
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
/// @security none
/// @path-param id: String "Room slug"
/// @body $AddLocalRequest "Local media descriptor plus the anonymous identity pair when there is no session"
/// @return 201: $PlaylistItem "The created playlist item"
/// @return 400: $ProblemBody application/problem+json "invalid_payload"
/// @return 403: $ProblemBody application/problem+json "unauthorized"
/// @return 404: $ProblemBody application/problem+json "Unknown room"
/// @return 409: $ProblemBody application/problem+json "playlist_limit"
/// @return 500: $ProblemBody application/problem+json "Store failure"
pub async fn add_local_handler(
    State(state): State<PlaylistState>,
    session: Session,
    Path(room_id): Path<String>,
    body: Option<Json<Value>>,
) -> Response {
    let req: AddLocalRequest = match decode_body(body) {
        Ok(req) => req,
        Err(error) => return error_response(error),
    };
    let params = AddLocalParams {
        local_media_id: req.local_media_id.clone(),
        name: req.name.clone(),
        mime_type: req.mime_type.clone(),
        size_bytes: req.size_bytes,
        duration_seconds: req.duration_seconds,
    };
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
        |room, ctx, actor| {
            let parsed = parse_add_local(&params)?;
            let item_id = add_local(room, &parsed, actor, ctx)?;
            Ok((item_id, None))
        },
    ))
    .await;
    match result {
        Ok(done) => match done
            .state
            .playlist
            .iter()
            .find(|item| item.id == done.value)
        {
            Some(item) => (
                StatusCode::CREATED,
                Json(serde_json::to_value(item).unwrap_or(Value::Null)),
            )
                .into_response(),
            None => error_response(PlaylistRestError::Internal),
        },
        Err(error) => error_response(error),
    }
}
