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

use super::{PlaylistState, ctx, decode_body, error_response};
use crate::routes::playlist_access::session_actor;
use crate::schema::playlist::{ImportRequest, ImportResponse};
use bakasync_domain::accounts::AccountRepo;
use bakasync_domain::state::now_ms;
use bakasync_media::proxy::SystemDns;
use bakasync_realtime::playlist_import::{authorize_import, import_entries};
use bakasync_realtime::playlist_live::allowlist;
use bakasync_realtime::playlist_rest::{
    PlaylistRestError, PlaylistStore, load_and_authorize, save_and_fanout,
};
use bakasync_ws::WsState;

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
/// @path-param id: String "Room slug"
/// @body $ImportRequest "Preview id and entry ids plus the anonymous identity pair when there is no session"
/// @return 200: $ImportResponse "The per-entry import outcome"
/// @return 400: $ProblemBody application/problem+json "invalid_payload"
/// @return 403: $ProblemBody application/problem+json "unauthorized"
/// @return 404: $ProblemBody application/problem+json "Unknown room or preview"
/// @return 500: $ProblemBody application/problem+json "Store failure"
pub async fn import_handler<S, A>(
    State(state): State<PlaylistState<S, A>>,
    session: Session,
    Path(room_id): Path<String>,
    body: Option<Json<Value>>,
) -> Response
where
    S: PlaylistStore + Clone + Send + Sync + 'static,
    A: AccountRepo + Clone + Send + Sync + 'static,
{
    let req: ImportRequest = match decode_body(body) {
        Ok(req) => req,
        Err(error) => return error_response(error),
    };
    // Validate through the same parser the socket used (preview id
    // non-empty, entry ids an array of strings): the envelope `type` is
    // filled in here because REST has no wire type.
    let Some((preview_id, entry_ids)) =
        bakasync_realtime::playlist_import::parse_import_payload_value(&serde_json::json!({
            "type": "playlist:import",
            "previewId": req.preview_id,
            "entryIds": req.entry_ids,
        }))
    else {
        return error_response(PlaylistRestError::InvalidPayload);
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
    let record = match state.rooms.load_preview(&preview_id).await {
        Ok(Some(record)) => record,
        Ok(None) => return error_response(PlaylistRestError::PreviewNotFound),
        Err(_) => return error_response(PlaylistRestError::Internal),
    };
    if authorize_import(&record, &room_id, access.caller.user_id()).is_err() {
        return error_response(PlaylistRestError::Unauthorized(
            "preview belongs to another room or caller",
        ));
    }
    let now = now_ms();
    let outcome = import_entries(
        &mut saved,
        &record,
        &entry_ids,
        &ctx(&access, now, &state.serve),
        &SystemDns,
        &allowlist(&crate::ws_config::ws_config_from_serve(&state.serve)),
    );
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
    let body = ImportResponse {
        outcome: bakasync_ws::schema::s2c_media::ImportOutcome::new(
            outcome
                .added
                .iter()
                .map(|item| bakasync_ws::schema::s2c_media::AddedItemView {
                    entry_id: item.entry_id.clone(),
                    item_id: item.item_id.clone(),
                })
                .collect(),
            outcome
                .skipped
                .iter()
                .map(|issue| bakasync_ws::schema::s2c_media::EntryIssueView {
                    entry_id: issue.entry_id.clone(),
                    reason: issue.reason.clone(),
                })
                .collect(),
            outcome
                .failed
                .iter()
                .map(|issue| bakasync_ws::schema::s2c_media::EntryIssueView {
                    entry_id: issue.entry_id.clone(),
                    reason: issue.reason.clone(),
                })
                .collect(),
        ),
    };
    (StatusCode::OK, Json(body)).into_response()
}
