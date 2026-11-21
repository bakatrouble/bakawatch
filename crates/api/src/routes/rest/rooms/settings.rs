//! `PATCH /api/rooms/{id}/settings`: room settings in one REST call
//! (`PLAN.md` §2.4).
//!
//! Body is a [`RoomSettingsPatch`](crate::routes::rest::schema::room_settings::RoomSettingsPatch)
//! JSON object with every field optional; absent means unchanged. `{}` is
//! valid and changes nothing (it still 404s unknown rooms and 403s callers
//! with no identity). Tri-state fields (`joinPassword`, `youtubeIframe`,
//! `displayName`) clear on explicit null; `defaultRole` rejects explicit
//! null (`invalid_payload`). This replaces the five WS
//! client-to-server room-setting messages (`room:password:set`,
//! `room:password:clear`, `room:default-role:set`,
//! `room:youtube-iframe:set`, `room:display-name:set`) plus the WS slug
//! upgrade (`room:slug:set`, SYNC-161); those message types no longer exist.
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
//! row and the Valkey record (rolling both back when the move refuses, like
//! the old WS upgrade did). Success fans out `room:snapshot` plus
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
use super::settings_patch::{SettingsError, apply_patch, authorize_and_validate, err};
use crate::routes::rest::schema::room_settings::RoomSettingsPatch;
use crate::auth::caller;
use bakasync_store::{AccountRepo, RenameOutcome, RoomRegistry};
use bakasync_ws::realtime::admission::Caller;
use bakasync_ws::realtime::delete::{check_owner, is_site_admin};
use bakasync_ws::realtime::delete_store::DeleteStore;
use bakasync_ws::realtime::dispatch::s2c::admission_changed_event;
use bakasync_ws::realtime::dispatch::snapshot::build_snapshot_value;
use bakasync_ws::realtime::state::{RoomState, now_ms};
use bakasync_ws::realtime::store::SaveRoomState;
use bakasync_ws::ws::schema::s2c::snapshot_payload;
use bakasync_ws::ws::{FanoutEvent, WsState};

/// Best-effort restore of the pre-request record after a refused slug move:
/// warn, never fail the refusal itself.
async fn restore_original<S>(rooms: &S, saved: &RoomState)
where
    S: SaveRoomState,
{
    if let Err(error) = rooms.save_room_state(saved).await {
        tracing::warn!(error = ?error, "room settings rollback failed; mutated record stays");
    }
}

/// Best-effort SQL rollback after the Valkey move refused a move the SQL
/// row already applied: warn, never fail the refusal itself.
async fn rollback_sql<A>(meta: &A, new: &str, old: &str, now: i64)
where
    A: RoomRegistry,
{
    if let Err(error) = meta.rename_room(new, old, now).await {
        tracing::warn!(error = ?error, "room settings SQL rollback failed; registry row points at the new slug");
    }
}

/// Fan out the post-change snapshot plus the admission notice, exactly like
/// the old WS paths did. A no-op without attached sockets. Shared with the
/// participant-role endpoint next door.
pub(crate) fn publish_changed(ws: Option<&WsState>, room: &str, state: &RoomState) {
    let Some(ws) = ws else { return };
    let youtube_default = ws.serve_config().youtube_iframe_default;
    ws.fanout().publish(FanoutEvent::room(
        room,
        build_snapshot_value(state, youtube_default),
    ));
    ws.fanout()
        .publish(FanoutEvent::room(room, admission_changed_event(state)));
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
    // is `invalid_payload`, like the old WS shape violations.
    let raw = body.as_ref();
    let patch: RoomSettingsPatch = if raw.iter().all(u8::is_ascii_whitespace) {
        RoomSettingsPatch::default()
    } else {
        match serde_json::from_slice(raw) {
            Ok(patch) => patch,
            Err(_) => return SettingsError::InvalidPayload.response(),
        }
    };
    let saved = match state.rooms.find_room(&room_id).await {
        Ok(Some(saved)) => saved,
        Ok(None) => return SettingsError::RoomNotFound.response(),
        Err(_) => return err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    };
    // Same identity source as `DELETE /api/rooms/{id}`: the session
    // account, or the anonymous pair in the body. No identity at all is
    // `forbidden`, like the delete path.
    let account = match caller::session_account(&state.accounts, &session).await {
        Ok(account) => account,
        Err(_) => return err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    };
    let actor: Caller = match account {
        Some(row) => caller::account_caller(&row),
        None => match (&patch.identity.user_id, &patch.identity.user_secret) {
            (Some(id), Some(secret)) if !id.trim().is_empty() && !secret.is_empty() => {
                Caller::Anonymous {
                    user_id: id.clone(),
                    user_secret: secret.clone(),
                }
            }
            _ => return SettingsError::Forbidden.response(),
        },
    };
    // Anonymous callers prove the pair against the stored hash before any
    // participant role is trusted (SYNC-190): without this, anyone knowing
    // a public participant id could send any secret and inherit its role.
    // A mismatch is `unauthorized`, like the playlist REST path — never a
    // downgrade that would still answer `{}` with 200.
    if let Caller::Anonymous {
        user_id,
        user_secret,
    } = &actor
    {
        let verified = match state
            .rooms
            .identity_matches(&saved.room_id, user_id, user_secret)
            .await
        {
            Ok(verified) => verified,
            Err(_) => return err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
        };
        if !verified {
            return SettingsError::Unauthorized.response();
        }
    }
    // Owner check (id match, plus the secret check for anonymous owners)
    // reuses the delete seam; moderators read off the participant entry.
    let owner = match check_owner(&state.rooms, &saved, &actor).await {
        Ok(owner) => owner,
        Err(_) => return err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    };
    let admin = is_site_admin(&actor);
    let patch = match authorize_and_validate(&saved, &actor, owner, admin, patch) {
        Ok(patch) => patch,
        Err(error) => return error.response(),
    };
    let mut next = saved.clone();
    if let Err(error) = apply_patch(&mut next, &patch).await {
        return error.response();
    }
    match patch.slug {
        Some(ref new) if *new != room_id => {
            // Persist the mutated record first so the move carries the new
            // settings; then the SQL row and the Valkey record move with
            // compensating rollback when the move refuses.
            if state.rooms.save_room_state(&next).await.is_err() {
                return err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error");
            }
            let now = now_ms();
            let mut sql_moved = false;
            match state.accounts.rename_room(&room_id, new, now).await {
                Ok(RenameOutcome::Renamed(_)) => sql_moved = true,
                // A missing SQL row is fine (pre-registry rooms) — Valkey
                // stays canonical, like the old WS upgrade.
                Ok(RenameOutcome::NotFound) => {}
                Ok(RenameOutcome::Taken) => {
                    restore_original(&state.rooms, &saved).await;
                    return SettingsError::SlugTaken.response();
                }
                Err(_) => {
                    restore_original(&state.rooms, &saved).await;
                    return err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error");
                }
            }
            match state.rooms.rename_room(&room_id, new, now).await {
                Ok(RenameOutcome::Renamed(moved)) => {
                    if let Some(ws) = &state.ws {
                        publish_changed(Some(ws), &moved.room_id, &moved);
                        ws.room_cache().evict(&room_id).await;
                    }
                    let youtube_default = state
                        .ws
                        .as_ref()
                        .map(|ws| ws.serve_config().youtube_iframe_default)
                        .unwrap_or(false);
                    (
                        StatusCode::OK,
                        Json(snapshot_payload(&moved, youtube_default)),
                    )
                        .into_response()
                }
                Ok(RenameOutcome::Taken) => {
                    if sql_moved {
                        rollback_sql(&state.accounts, new, &room_id, now).await;
                    }
                    restore_original(&state.rooms, &saved).await;
                    SettingsError::SlugTaken.response()
                }
                Ok(RenameOutcome::NotFound) => {
                    if sql_moved {
                        rollback_sql(&state.accounts, new, &room_id, now).await;
                    }
                    restore_original(&state.rooms, &saved).await;
                    SettingsError::RoomNotFound.response()
                }
                Err(_) => {
                    if sql_moved {
                        rollback_sql(&state.accounts, new, &room_id, now).await;
                    }
                    restore_original(&state.rooms, &saved).await;
                    err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error")
                }
            }
        }
        _ => {
            // One persistence step for every non-slug change.
            if state.rooms.save_room_state(&next).await.is_err() {
                return err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error");
            }
            publish_changed(state.ws.as_ref(), &room_id, &next);
            let youtube_default = state
                .ws
                .as_ref()
                .map(|ws| ws.serve_config().youtube_iframe_default)
                .unwrap_or(false);
            (
                StatusCode::OK,
                Json(snapshot_payload(&next, youtube_default)),
            )
                .into_response()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bakasync_ws::realtime::state::{
        OwnerKind, Participant, Role, add_participant, create_room_state,
    };

    #[tokio::test]
    async fn fan_out_carries_snapshot_and_admission() {
        use bakasync_ws::ws::schema::s2c::RoomSnapshotPayload;

        let ws = WsState::new();
        let mut rx = ws.subscribe();
        let mut saved = create_room_state("room-1", "owner-1", OwnerKind::User, 100);
        add_participant(
            &mut saved,
            "owner-1",
            Participant::new(Role::Owner, 100),
            100,
        );
        publish_changed(Some(&ws), "room-1", &saved);
        let mut events = Vec::new();
        while let Ok(event) = rx.try_recv() {
            events.push(event.value);
        }
        assert_eq!(events.len(), 2, "snapshot plus admission_changed");
        assert_eq!(events[0]["type"], "room:snapshot");
        assert_eq!(events[1]["type"], "room:admission:changed");
        // The 200 body is the same snapshot payload shape the socket gets.
        let payload = snapshot_payload(&saved, false);
        let round_tripped: RoomSnapshotPayload =
            serde_json::from_value(serde_json::to_value(&payload).expect("payload serializes"))
                .expect("payload round-trips");
        assert_eq!(round_tripped.room_id, "room-1");
        assert_eq!(
            round_tripped.room_security.admission_version,
            saved.room_security.admission_version
        );
    }
}
