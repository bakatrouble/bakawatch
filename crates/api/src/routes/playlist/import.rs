//! Playlist import over REST (`POST /api/rooms/{id}/playlist/import`):
//! preview entries become playlist items with per-entry outcomes.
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
use bakawatch_realtime::playlist::import::outcome_view;
use bakawatch_realtime::playlist::rest::PlaylistRestError;
use bakawatch_realtime::playlist::rest::mutation::{RestIdentity, RestMutation, import_preview};
use bakawatch_realtime::room::state::now_ms;
use bakawatch_schema::http::{ImportRequest, ImportResponse};

/// Import preview entries into the playlist.
///
/// The same per-entry outcome the socket answered with: unknown ids are
/// skipped, duplicates and full playlists spill to `skipped`, unavailable or
/// rejected entries land in `failed`. The room gets `room:snapshot` through
/// the shared fan-out.
/// @route POST /api/rooms/{id}/playlist/import
/// @tag Rooms
/// @scope http
/// @security sessionCookie
/// @security none
/// @path-param id: String "Room slug"
/// @body $ImportRequest "Preview id and entry ids plus the anonymous identity pair when there is no session"
/// @return 200: $ImportResponse "The per-entry import outcome"
/// @return 400: $ProblemBody application/problem+json "invalid_payload"
/// @return 403: $ProblemBody application/problem+json "unauthorized"
/// @return 404: $ProblemBody application/problem+json "Unknown room or preview"
/// @return 500: $ProblemBody application/problem+json "Store failure"
pub async fn import_handler(
    State(state): State<PlaylistState>,
    session: Session,
    Path(room_id): Path<String>,
    body: Option<Json<Value>>,
) -> Response {
    let req: ImportRequest = match decode_body(body) {
        Ok(req) => req,
        Err(error) => return error_response(error),
    };
    // Validate through the same parser the socket used (preview id
    // non-empty, entry ids an array of strings): the envelope `type` is
    // filled in here because REST has no wire type.
    let Some((preview_id, entry_ids)) =
        bakawatch_realtime::playlist::import::parse_import_payload_value(&serde_json::json!({
            "type": "playlist:import",
            "previewId": req.preview_id,
            "entryIds": req.entry_ids,
        }))
    else {
        return error_response(PlaylistRestError::InvalidPayload);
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
    let done = match Box::pin(import_preview(
        &state.store,
        mutation,
        &room_id,
        identity,
        now_ms(),
        &preview_id,
        &entry_ids,
    ))
    .await
    {
        Ok(done) => done,
        Err(error) => return error_response(error),
    };
    let body = ImportResponse {
        outcome: outcome_view(&done.value),
    };
    (StatusCode::OK, Json(body)).into_response()
}
