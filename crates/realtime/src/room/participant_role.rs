use std::future::Future;

use crate::room::actionlog::{append_with_limit, participant_action_entry};
use crate::room::moderation::{ActorError, resolve_actor};
use crate::room::security::{ParticipantRoleError, set_participant_role};
use crate::room::state::now_ms;
use crate::room::store::{RoomStateUpdateError, room_state_update};
use bakawatch_schema::room::caller::Caller;
use bakawatch_schema::room::{Role, RoomState};
use bakawatch_schema::shared::FanoutEvent;

use crate::dispatch::join::capabilities_event;
use crate::hub::RoomHub;
use crate::hub::changes::publish_room_changed;
use crate::room::lifecycle::delete::check_owner;
use bakawatch_store::Store;

/// Why a role change was refused or failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoleRefusal {
    /// `owner` as the new role, or a blank target.
    InvalidPayload,
    /// No session and no anonymous pair.
    Forbidden,
    /// Anonymous secret mismatch, or the caller is not the owner.
    Unauthorized,
    /// Unknown room.
    RoomNotFound,
    /// The target is not a participant.
    TargetNotInRoom,
    /// The target is the room owner.
    CannotChangeOwner,
    /// A store or session-backend failure.
    Internal,
}

/// One role change as the api received it.
pub struct RoleAttempt<'a, F> {
    /// Room to change.
    pub room_id: &'a str,
    /// Participant whose role changes (untrimmed; trimmed here).
    pub target: &'a str,
    /// The new role.
    pub role: Role,
    /// The session's account, resolved after the room lookup.
    pub session_actor: F,
    /// The anonymous `(userId, userSecret)` pair from the body, if sent.
    pub anonymous: Option<(&'a str, &'a str)>,
    /// Room action-log cap (the configured `ROOM_ACTION_LOG_LIMIT`).
    pub action_log_limit: u32,
}

/// Run a role change and publish it to the room's sockets.
///
/// The target's own sockets get a targeted `session:capabilities` with the
/// new role, so their client and the server-side gate both see it; the room
/// gets the snapshot and the admission change.
///
/// # Errors
/// [`RoleRefusal`] for the refusal or failure the api maps to a status.
pub async fn set_role<F>(
    store: &Store,
    hub: Option<&RoomHub>,
    attempt: RoleAttempt<'_, F>,
) -> Result<RoomState, RoleRefusal>
where
    F: Future<Output = Result<Option<Caller>, ()>>,
{
    // The live record is canonical; the SQL registry holds the rename row
    // and the creation-time snapshot.
    let saved = match store.live.get_state(attempt.room_id).await {
        Ok(Some(saved)) => saved,
        Ok(None) => return Err(RoleRefusal::RoomNotFound),
        Err(_) => return Err(RoleRefusal::Internal),
    };
    let actor = resolve_actor(store, &saved, attempt.session_actor, attempt.anonymous)
        .await
        .map_err(|error| match error {
            ActorError::Forbidden => RoleRefusal::Forbidden,
            ActorError::Unauthorized => RoleRefusal::Unauthorized,
            ActorError::Internal => RoleRefusal::Internal,
        })?;
    let owner = check_owner(store, &saved, &actor)
        .await
        .map_err(|_| RoleRefusal::Internal)?;
    if !owner {
        return Err(RoleRefusal::Unauthorized);
    }
    // Only `moderator` and `guest` may be assigned; `owner` never moves by
    // role edit (ownership moves only via transfer).
    if attempt.role == Role::Owner {
        return Err(RoleRefusal::InvalidPayload);
    }
    let target = attempt.target.trim();
    if target.is_empty() {
        return Err(RoleRefusal::InvalidPayload);
    }
    let now = now_ms();
    let (next, ()) = room_state_update(store, attempt.room_id, |state: &mut RoomState| {
        set_participant_role(state, target, attempt.role, now)?;
        append_with_limit(
            state,
            participant_action_entry(
                "participant.role",
                actor.user_id(),
                target,
                attempt.role,
                now,
            ),
            attempt.action_log_limit,
        );
        Ok::<(), ParticipantRoleError>(())
    })
    .await
    .map_err(|error| match error {
        RoomStateUpdateError::Mutate(ParticipantRoleError::UnknownParticipant) => {
            RoleRefusal::TargetNotInRoom
        }
        RoomStateUpdateError::Mutate(ParticipantRoleError::CannotChangeOwner) => {
            RoleRefusal::CannotChangeOwner
        }
        RoomStateUpdateError::NotFound => RoleRefusal::RoomNotFound,
        _ => RoleRefusal::Internal,
    })?;
    if let Some(hub) = hub {
        publish_room_changed(hub, attempt.room_id, &next);
        hub.fanout().publish(FanoutEvent::room_target(
            attempt.room_id,
            target,
            capabilities_event(attempt.room_id, target, attempt.role),
        ));
    }
    Ok(next)
}
