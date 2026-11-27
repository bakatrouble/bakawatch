//! `PATCH /api/rooms/{id}/settings`: validate the patch against the caller's
//! role, apply it all-or-nothing, persist, rename the slug when asked, and
//! publish the change. The api maps the outcome to a status code.

use std::future::Future;

use bakawatch_schema::instant::from_unix_millis;

use bakawatch_schema::room::caller::Caller;
use bakawatch_schema::room::rules::state::now_ms;
use bakawatch_schema::room::{Role, RoomState, SponsorBlockPatch};
use bakawatch_schema::shared::FanoutEvent;
use bakawatch_store::Store;
use bakawatch_store::repos::rooms::RenameOutcome;

use crate::dispatch::s2c::room_renamed_event;
use crate::hub::RoomHub;
use crate::room::lifecycle::delete::check_owner;

pub mod sponsor;
pub mod validate;

use crate::room::store::{RoomStateUpdateError, room_state_update};
use validate::{apply_patch_with, authorize_and_validate, hash_join_change};

/// Settings to change. Absent fields stay unchanged; the tri-state fields
/// use `Some(None)` for an explicit null (clear).
#[allow(
    clippy::option_option,
    reason = "serde three-state fields (absent/null/value)."
)]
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
    /// SponsorBlock on/off and per-category modes (owner only).
    pub sponsor_block: Option<SponsorBlockPatch>,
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
pub async fn patch_settings<F>(
    store: &Store,
    hub: Option<&RoomHub>,
    attempt: SettingsAttempt<'_, F>,
) -> Result<RoomState, SettingsRefusal>
where
    F: Future<Output = Result<Option<Caller>, ()>>,
{
    // The live record is canonical; the SQL registry holds the rename row
    // and the creation-time snapshot.
    let saved = match store.live.get_state(attempt.room_id).await {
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
        let hash = store
            .live
            .identity_hash(&saved.room_id, user_id)
            .await
            .map_err(|_| SettingsRefusal::Internal)?;
        let verified = crate::identity::stored_identity_matches(hash.as_deref(), user_secret);
        if !verified {
            return Err(SettingsRefusal::Unauthorized);
        }
    }
    let owner = check_owner(store, &saved, &actor)
        .await
        .map_err(|_| SettingsRefusal::Internal)?;
    let admin = actor.is_site_admin();
    let patch = authorize_and_validate(&saved, &actor, owner, admin, attempt.patch)?;
    // The password hash is computed before the write; the fenced write below
    // applies the patch to the record it re-reads, so a concurrent edit to
    // another field is kept.
    let join = hash_join_change(&patch).await?;
    let (written, ()) = room_state_update(store, attempt.room_id, |state: &mut RoomState| {
        apply_patch_with(state, &patch, &join)
    })
    .await
    .map_err(|error| SettingsRefusal::from(&error))?;
    match patch.slug {
        Some(ref new) if *new != attempt.room_id => {
            rename(store, hub, &saved, &written, attempt.room_id, new).await
        }
        _ => {
            if let Some(hub) = hub {
                hub.publish_room_changed(attempt.room_id, &written);
            }
            Ok(written)
        }
    }
}

/// The slug-change path: the patch is already stored (`written`); move the
/// durable row and the live key families together, rolling the record back
/// when the move refuses.
async fn rename(
    store: &Store,
    hub: Option<&RoomHub>,
    saved: &RoomState,
    written: &RoomState,
    room_id: &str,
    new: &str,
) -> Result<RoomState, SettingsRefusal> {
    let now = now_ms();
    match store
        .rooms
        .rename_room(room_id, new, from_unix_millis(now))
        .await
    {
        Ok(RenameOutcome::Renamed(moved)) => {
            if let Some(hub) = hub {
                // Sockets still joined to the old slug hear the move on the
                // old channel; the snapshot below goes to the new one.
                hub.fanout().publish(FanoutEvent::room(
                    room_id,
                    room_renamed_event(room_id, &moved.room_id),
                ));
                hub.publish_room_changed(&moved.room_id, &moved);
                hub.room_cache().evict(room_id).await;
            }
            Ok(*moved)
        }
        Ok(RenameOutcome::Taken) => {
            restore_original(store, room_id, saved, written).await;
            Err(SettingsRefusal::SlugTaken)
        }
        Ok(RenameOutcome::NotFound) => {
            restore_original(store, room_id, saved, written).await;
            Err(SettingsRefusal::RoomNotFound)
        }
        Err(_) => {
            restore_original(store, room_id, saved, written).await;
            Err(SettingsRefusal::Internal)
        }
    }
}

/// Undo the settings write after a refused rename. The record is restored
/// only while it still holds what this request wrote: an edit that landed
/// since is kept, never overwritten by the snapshot.
async fn restore_original(store: &Store, room_id: &str, saved: &RoomState, written: &RoomState) {
    let written_revision = written.revision;
    match room_state_update(store, room_id, |state: &mut RoomState| {
        if state.revision != written_revision {
            return Err(());
        }
        state.clone_from(saved);
        Ok(())
    })
    .await
    {
        Ok(_) | Err(RoomStateUpdateError::Mutate(())) => {}
        Err(error) => {
            tracing::warn!(error = ?error, "room settings rollback failed; mutated record stays");
        }
    }
}

impl From<&RoomStateUpdateError<SettingsRefusal>> for SettingsRefusal {
    /// Map a failed settings write: a refused patch keeps its refusal, a vanished
    /// room is not found, anything else is internal.
    fn from(error: &RoomStateUpdateError<SettingsRefusal>) -> Self {
        match error {
            RoomStateUpdateError::Mutate(refusal) => *refusal,
            RoomStateUpdateError::NotFound => SettingsRefusal::RoomNotFound,
            _ => SettingsRefusal::Internal,
        }
    }
}
