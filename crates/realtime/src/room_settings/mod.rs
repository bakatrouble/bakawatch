//! `PATCH /api/rooms/{id}/settings`: validate the patch against the caller's
//! role, apply it all-or-nothing, persist, rename the slug when asked, and
//! publish the change. The api maps the outcome to a status code.

use std::future::Future;

use bakasync_domain::caller::Caller;
use bakasync_domain::state::{Role, RoomState, now_ms};
use bakasync_store::{RenameOutcome, RoomRegistry};

use crate::delete::{check_owner, is_site_admin};
use crate::delete_store::DeleteStore;
use crate::hub::RoomHub;
use crate::hub::changes::publish_room_changed;
use crate::store::SaveRoomState;

pub mod validate;

use validate::{apply_patch, authorize_and_validate};

/// Settings to change. Absent fields stay unchanged; the tri-state fields
/// use `Some(None)` for an explicit null (clear).
#[allow(clippy::option_option)] // serde three-state fields (absent/null/value).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SettingsPatch {
    /// `Some(None)` clears the join password.
    pub join_password: Option<Option<String>>,
    /// `Some(Some(role))` sets the default join role; `Some(None)` is refused.
    pub default_role: Option<Option<Role>>,
    /// `Some(None)` clears the IFrame setting.
    pub youtube_iframe: Option<Option<bool>>,
    /// `Some(None)` clears the display name.
    pub display_name: Option<Option<String>>,
    /// Requested new slug (renames the room).
    pub slug: Option<String>,
}

/// Why a settings change was refused or failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsRefusal {
    /// A value is not acceptable (empty password, `owner` role, bad shape).
    InvalidPayload,
    /// The caller lacks the role a requested field needs.
    Unauthorized,
    /// No session and no anonymous pair.
    Forbidden,
    /// Unknown room.
    RoomNotFound,
    /// The requested slug is taken.
    SlugTaken,
    /// The requested slug is not a valid custom slug.
    SlugInvalid,
    /// A store or session-backend failure.
    Internal,
}

/// One settings change as the api received it.
pub struct SettingsAttempt<'a, F> {
    /// Room to change.
    pub room_id: &'a str,
    /// The requested changes.
    pub patch: SettingsPatch,
    /// The session's account, resolved after the room lookup.
    pub session_actor: F,
    /// The anonymous `(userId, userSecret)` pair from the body, if sent.
    pub anonymous: Option<(&'a str, &'a str)>,
}

/// Run a settings change. Returns the stored room (under its new slug after
/// a rename) for the 200 body.
///
/// # Errors
/// [`SettingsRefusal`] for the refusal or failure the api maps to a status.
pub async fn patch_settings<S, A, F>(
    rooms: &S,
    accounts: &A,
    hub: Option<&RoomHub>,
    attempt: SettingsAttempt<'_, F>,
) -> Result<RoomState, SettingsRefusal>
where
    S: DeleteStore + RoomRegistry + SaveRoomState,
    A: RoomRegistry,
    F: Future<Output = Result<Option<Caller>, ()>>,
{
    let saved = match rooms.find_room(attempt.room_id).await {
        Ok(Some(saved)) => saved,
        Ok(None) => return Err(SettingsRefusal::RoomNotFound),
        Err(_) => return Err(SettingsRefusal::Internal),
    };
    let session = attempt
        .session_actor
        .await
        .map_err(|()| SettingsRefusal::Internal)?;
    let actor = match session {
        Some(caller) => caller,
        None => match attempt.anonymous {
            Some((id, secret)) if !id.trim().is_empty() && !secret.is_empty() => {
                Caller::Anonymous {
                    user_id: id.to_owned(),
                    user_secret: secret.to_owned(),
                }
            }
            _ => return Err(SettingsRefusal::Forbidden),
        },
    };
    // Anonymous callers prove the pair against the stored hash before any
    // participant role is trusted: a mismatch is `unauthorized`.
    if let Caller::Anonymous {
        user_id,
        user_secret,
    } = &actor
    {
        let verified = rooms
            .identity_matches(&saved.room_id, user_id, user_secret)
            .await
            .map_err(|_| SettingsRefusal::Internal)?;
        if !verified {
            return Err(SettingsRefusal::Unauthorized);
        }
    }
    let owner = check_owner(rooms, &saved, &actor)
        .await
        .map_err(|_| SettingsRefusal::Internal)?;
    let admin = is_site_admin(&actor);
    let patch = authorize_and_validate(&saved, &actor, owner, admin, attempt.patch)?;
    let mut next = saved.clone();
    apply_patch(&mut next, &patch).await?;
    match patch.slug {
        Some(ref new) if *new != attempt.room_id => {
            rename(rooms, accounts, hub, &saved, next, attempt.room_id, new).await
        }
        _ => {
            rooms
                .save_room_state(&next)
                .await
                .map_err(|_| SettingsRefusal::Internal)?;
            if let Some(hub) = hub {
                publish_room_changed(hub, attempt.room_id, &next);
            }
            Ok(next)
        }
    }
}

/// The slug-change path: persist the mutated record, move the SQL registry
/// row and then the Valkey record, rolling both back when a step refuses.
async fn rename<S, A>(
    rooms: &S,
    accounts: &A,
    hub: Option<&RoomHub>,
    saved: &RoomState,
    next: RoomState,
    room_id: &str,
    new: &str,
) -> Result<RoomState, SettingsRefusal>
where
    S: DeleteStore + RoomRegistry + SaveRoomState,
    A: RoomRegistry,
{
    rooms
        .save_room_state(&next)
        .await
        .map_err(|_| SettingsRefusal::Internal)?;
    let now = now_ms();
    let mut sql_moved = false;
    match accounts.rename_room(room_id, new, now).await {
        Ok(RenameOutcome::Renamed(_)) => sql_moved = true,
        // A missing SQL row is fine (pre-registry rooms): Valkey stays canonical.
        Ok(RenameOutcome::NotFound) => {}
        Ok(RenameOutcome::Taken) => {
            restore_original(rooms, saved).await;
            return Err(SettingsRefusal::SlugTaken);
        }
        Err(_) => {
            restore_original(rooms, saved).await;
            return Err(SettingsRefusal::Internal);
        }
    }
    let refusal = match rooms.rename_room(room_id, new, now).await {
        Ok(RenameOutcome::Renamed(moved)) => {
            if let Some(hub) = hub {
                publish_room_changed(hub, &moved.room_id, &moved);
                hub.room_cache().evict(room_id).await;
            }
            return Ok(*moved);
        }
        Ok(RenameOutcome::Taken) => SettingsRefusal::SlugTaken,
        Ok(RenameOutcome::NotFound) => SettingsRefusal::RoomNotFound,
        Err(_) => SettingsRefusal::Internal,
    };
    if sql_moved {
        rollback_sql(accounts, new, room_id, now).await;
    }
    restore_original(rooms, saved).await;
    Err(refusal)
}

async fn restore_original<S: SaveRoomState>(rooms: &S, saved: &RoomState) {
    if let Err(error) = rooms.save_room_state(saved).await {
        tracing::warn!(error = ?error, "room settings rollback failed; mutated record stays");
    }
}

async fn rollback_sql<A: RoomRegistry>(meta: &A, new: &str, old: &str, now: i64) {
    if let Err(error) = meta.rename_room(new, old, now).await {
        tracing::warn!(error = ?error, "room settings SQL rollback failed; registry row points at the new slug");
    }
}
