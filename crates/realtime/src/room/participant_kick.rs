//! Kick a participant out of the room.
//!
//! Who may kick: the owner kicks any participant except themself; a
//! moderator kicks guests only. Guests and anyone else are refused. The
//! target's row is removed, a `participant.kick` entry is logged with the
//! actor and target, the target's sockets get a targeted `room:kicked`
//! (the transport then drops the room from their membership), and the room
//! gets the snapshot and the presence batch. A kicked user may rejoin at
//! once; nothing is blocked.

use std::convert::Infallible;
use std::future::Future;

use crate::dispatch::presence_batch_event;
use crate::dispatch::s2c::{presence_entries, room_kicked_event};
use crate::hub::RoomHub;
use crate::hub::changes::publish_room_changed;
use crate::room::actionlog::{append_with_limit, participant_action_entry};
use crate::room::lifecycle::delete::check_owner;
use crate::room::moderation::{ActorError, resolve_actor};
use crate::room::state::{now_ms, remove_participant};
use crate::room::store::{RoomStateUpdateError, room_state_update};
use bakawatch_schema::room::caller::Caller;
use bakawatch_schema::room::{Role, RoomState};
use bakawatch_schema::shared::FanoutEvent;
use bakawatch_store::Store;

/// Why a kick was refused or failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KickRefusal {
    /// No session and no anonymous pair.
    Forbidden,
    /// Anonymous secret mismatch, the caller is neither owner nor
    /// moderator, or the target is outside the moderator's reach.
    Unauthorized,
    /// Unknown room.
    RoomNotFound,
    /// The target is not a participant (or the target id is blank).
    TargetNotInRoom,
    /// The caller named themself.
    CannotKickSelf,
    /// A store or session-backend failure.
    Internal,
}

/// One kick as the api received it.
pub struct KickAttempt<'a, F> {
    /// Room to kick from.
    pub room_id: &'a str,
    /// Participant to remove (untrimmed; trimmed here).
    pub target: &'a str,
    /// The session's account, resolved after the room lookup.
    pub session_actor: F,
    /// The anonymous `(userId, userSecret)` pair from the body, if sent.
    pub anonymous: Option<(&'a str, &'a str)>,
    /// Room action-log cap (the configured `ROOM_ACTION_LOG_LIMIT`).
    pub action_log_limit: u32,
}

/// Whether `actor` may remove a participant holding `target_role`.
///
/// The owner may remove anyone; a moderator may remove guests only.
fn may_kick(actor_is_owner: bool, actor_role: Option<Role>, target_role: Role) -> bool {
    if actor_is_owner {
        return true;
    }
    actor_role == Some(Role::Moderator) && target_role == Role::Guest
}

/// Remove `attempt.target` from the room and publish the removal.
///
/// # Errors
/// [`KickRefusal`] for the refusal or failure the api maps to a status.
pub async fn apply_kick<F>(
    store: &Store,
    hub: Option<&RoomHub>,
    attempt: KickAttempt<'_, F>,
) -> Result<RoomState, KickRefusal>
where
    F: Future<Output = Result<Option<Caller>, ()>>,
{
    let saved = match store.live.get_state(attempt.room_id).await {
        Ok(Some(saved)) => saved,
        Ok(None) => return Err(KickRefusal::RoomNotFound),
        Err(_) => return Err(KickRefusal::Internal),
    };
    let actor = resolve_actor(store, &saved, attempt.session_actor, attempt.anonymous)
        .await
        .map_err(|error| match error {
            ActorError::Forbidden => KickRefusal::Forbidden,
            ActorError::Unauthorized => KickRefusal::Unauthorized,
            ActorError::Internal => KickRefusal::Internal,
        })?;
    let actor_is_owner = check_owner(store, &saved, &actor)
        .await
        .map_err(|_| KickRefusal::Internal)?;
    let actor_role = saved.participants.get(actor.user_id()).map(|p| p.role);
    if !actor_is_owner && actor_role != Some(Role::Moderator) {
        return Err(KickRefusal::Unauthorized);
    }
    let target = attempt.target.trim();
    if target.is_empty() {
        return Err(KickRefusal::TargetNotInRoom);
    }
    if target == actor.user_id() {
        return Err(KickRefusal::CannotKickSelf);
    }
    let target_role = saved
        .participants
        .get(target)
        .map(|participant| participant.role)
        .ok_or(KickRefusal::TargetNotInRoom)?;
    if !may_kick(actor_is_owner, actor_role, target_role) {
        return Err(KickRefusal::Unauthorized);
    }

    let now = now_ms();
    let (next, ()) = room_state_update(store, attempt.room_id, |state: &mut RoomState| {
        remove_participant(state, target, now);
        append_with_limit(
            state,
            participant_action_entry(
                "participant.kick",
                actor.user_id(),
                target,
                target_role,
                now,
            ),
            attempt.action_log_limit,
        );
        Ok::<(), Infallible>(())
    })
    .await
    .map_err(|error| match error {
        RoomStateUpdateError::NotFound => KickRefusal::RoomNotFound,
        _ => KickRefusal::Internal,
    })?;

    if let Some(hub) = hub {
        // The kicked notice goes first: once the transport has dropped the
        // room from the target's socket, the room-wide events below skip it.
        hub.fanout().publish(FanoutEvent::room_target(
            attempt.room_id,
            target,
            room_kicked_event(attempt.room_id),
        ));
        publish_room_changed(hub, attempt.room_id, &next);
        hub.fanout().publish(FanoutEvent::room(
            attempt.room_id,
            presence_batch_event(attempt.room_id, presence_entries(&next)),
        ));
    }
    Ok(next)
}
