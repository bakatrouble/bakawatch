//! `PATCH /api/rooms/{id}/settings`: room settings in one REST call
//!
//! Body is a [`RoomSettingsPatch`](crate::routes::schema::room_settings::RoomSettingsPatch)
//! JSON object with every field optional; absent means unchanged. `{}` is
//! valid and changes nothing (it still 404s unknown rooms and 403s callers
//! with no identity). Tri-state fields (`joinPassword`, `youtubeIframe`,
//! `displayName`) clear on explicit null; `defaultRole` rejects explicit
//! null (`invalid_payload`). This replaces the five WS
//! client-to-server room-setting messages (`room:password:set`,
//! `room:password:clear`, `room:default-role:set`,
//! `room:youtube-iframe:set`, `room:display-name:set`) plus the WS slug
//! upgrade (`room:slug:set`); that message type does not exist.
//!
//! Authorization matches the WS rules exactly: passwords, the default role,
//! and the slug are owner-only; the display name admits moderators too; the
//! YouTube IFrame setting additionally admits site admins in any room; the
//! slug additionally requires a signed-in account owner (anonymous owners
//! get `unauthorized`). Identity comes from the same source as
//! `DELETE /api/rooms/{id}`: the session account, or the anonymous
//! `userId + userSecret` pair in the body (verified against the stored
//! identity hash before any participant role is trusted).
//!
//! All fields validate before anything persists, so a bad field changes
//! nothing (all-or-nothing). Non-slug changes land in one `SET`; a slug
//! change persists the mutated record first, then moves the SQL registry
//! row and the Valkey record (rolling both back when the move refuses).
//! Success fans out `room:snapshot` plus
//! `room:admission:changed` to the room's sockets and answers `200` with
//! the snapshot payload (carrying the new `roomId` after a rename, and the
//! new `admissionVersion` in `roomSecurity`).

use axum::{
    Json,
    body::Bytes,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use tower_sessions::Session;

use super::RoomsState;
use super::settings_patch::into_settings_patch;
use crate::routes::http_problem::problem_response;
use crate::schema::room_settings::RoomSettingsPatch;
use bakasync_auth::caller;
use bakasync_domain::accounts::AccountRepo;
use bakasync_realtime::delete_store::DeleteStore;
use bakasync_realtime::room_settings::{SettingsAttempt, SettingsRefusal, patch_settings};
use bakasync_realtime::store::SaveRoomState;
use bakasync_store::RoomRegistry;
use bakasync_wire::snapshot::snapshot_payload;
use bakasync_ws::WsState;

fn err(status: StatusCode, code: &str) -> Response {
    problem_response(status, code, None)
}

/// The HTTP response for a refused or failed settings change.
fn refusal_response(refusal: SettingsRefusal) -> Response {
    match refusal {
        SettingsRefusal::InvalidPayload => err(StatusCode::BAD_REQUEST, "invalid_payload"),
        SettingsRefusal::Unauthorized => err(StatusCode::FORBIDDEN, "unauthorized"),
        SettingsRefusal::Forbidden => err(StatusCode::FORBIDDEN, "forbidden"),
        SettingsRefusal::RoomNotFound => err(StatusCode::NOT_FOUND, "room_not_found"),
        SettingsRefusal::SlugTaken => err(StatusCode::CONFLICT, "slug_taken"),
        SettingsRefusal::SlugInvalid => err(StatusCode::BAD_REQUEST, "slug_invalid"),
        SettingsRefusal::Internal => err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    }
}

/// Update room settings.
/// Every body field is optional; absent means unchanged. `{}` changes
/// nothing. Tri-state fields clear on null: `joinPassword`, `youtubeIframe`,
/// `displayName`. `defaultRole` rejects explicit null (`invalid_payload`).
/// `slug` renames the room (signed-in owner only).
/// @route PATCH /api/rooms/{id}/settings
/// @tag Rooms
/// @scope http
/// @security sessionCookie
/// @path-param id: String "Room slug"
/// @body $RoomSettingsPatch "Settings to change; absent fields stay unchanged (defaultRole rejects explicit null)"
/// @return 200: $RoomSnapshotPayload "Updated room state; the new roomId after a rename"
/// @return 400: $ProblemBody application/problem+json "Bad JSON shape or field value"
/// @return 403: $ProblemBody application/problem+json "Missing identity, or a field needs a role the caller lacks"
/// @return 404: $ProblemBody application/problem+json "Unknown room"
/// @return 409: $ProblemBody application/problem+json "Slug already taken"
/// @return 500: $ProblemBody application/problem+json "Store failure"
#[allow(clippy::too_many_lines)] // settings validation pipeline; phases share the loaded state and actor.
pub async fn patch_room_settings<S, A>(
    State(state): State<RoomsState<S, A>>,
    session: Session,
    Path(room_id): Path<String>,
    body: Bytes,
) -> Response
where
    S: DeleteStore + RoomRegistry + SaveRoomState + Clone + Send + Sync + 'static,
    A: AccountRepo + RoomRegistry + Clone + Send + Sync + 'static,
{
    // An empty body reads as `{}`; anything that is not a JSON object body
    // is `invalid_payload`, like the other shape violations.
    let raw = body.as_ref();
    let patch: RoomSettingsPatch = if raw.iter().all(u8::is_ascii_whitespace) {
        RoomSettingsPatch::default()
    } else {
        match serde_json::from_slice(raw) {
            Ok(patch) => patch,
            Err(_) => return refusal_response(SettingsRefusal::InvalidPayload),
        }
    };
    let session_actor = async {
        caller::session_account(&state.accounts, &session)
            .await
            .map(|account| account.as_ref().map(caller::account_caller))
            .map_err(|_| ())
    };
    let anonymous = match (&patch.identity.user_id, &patch.identity.user_secret) {
        (Some(id), Some(secret)) => Some((id.as_str(), secret.as_str())),
        _ => None,
    };
    let attempt = SettingsAttempt {
        room_id: &room_id,
        patch: into_settings_patch(&patch),
        session_actor,
        anonymous,
    };
    let hub = state.ws.as_ref().map(WsState::hub);
    match patch_settings(&state.rooms, &state.accounts, hub, attempt).await {
        Ok(next) => {
            let youtube_default = state
                .ws
                .as_ref()
                .is_some_and(|ws| ws.serve_config().youtube_iframe_default);
            (
                StatusCode::OK,
                Json(snapshot_payload(&next, youtube_default)),
            )
                .into_response()
        }
        Err(refusal) => refusal_response(refusal),
    }
}
