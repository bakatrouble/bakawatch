//! `PUT /api/rooms/{id}/participants/{userId}/role`: the owner sets a
//! participant's role. Identity is the session account or the anonymous pair
//! (proven against the stored secret); only the owner may change roles.

use std::future::Future;

use crate::room::security::{ParticipantRoleError, set_participant_role};
use crate::room::state::now_ms;
use bakawatch_schema::room::caller::Caller;
use bakawatch_schema::room::{Role, RoomState};

use crate::hub::RoomHub;
use crate::hub::changes::publish_room_changed;
use crate::room::lifecycle::delete::check_owner;
use bakawatch_store::seams::SaveRoomState;
use bakawatch_store::store::LiveRooms;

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
}

/// Run a role change and publish it to the room's sockets.
///
/// # Errors
/// [`RoleRefusal`] for the refusal or failure the api maps to a status.
pub async fn set_role<F>(
    live: &LiveRooms,
    hub: Option<&RoomHub>,
    attempt: RoleAttempt<'_, F>,
) -> Result<RoomState, RoleRefusal>
where
    F: Future<Output = Result<Option<Caller>, ()>>,
{
    // The live record is canonical; the SQL registry holds the rename row
    // and the creation-time snapshot.
    let saved = match live.get_state(attempt.room_id).await {
        Ok(Some(saved)) => saved,
        Ok(None) => return Err(RoleRefusal::RoomNotFound),
        Err(_) => return Err(RoleRefusal::Internal),
    };
    let session = attempt
        .session_actor
        .await
        .map_err(|()| RoleRefusal::Internal)?;
    let actor = match session {
        Some(caller) => caller,
        None => match attempt.anonymous {
            Some((id, secret)) if !id.trim().is_empty() && !secret.is_empty() => {
                Caller::Anonymous {
                    user_id: id.to_owned(),
                    user_secret: secret.to_owned(),
                }
            }
            _ => return Err(RoleRefusal::Forbidden),
        },
    };
    // Anonymous callers prove the pair against the stored hash before any
    // role decision is trusted: without this, anyone knowing a public
    // participant id could send any secret and inherit its role.
    if let Caller::Anonymous {
        user_id,
        user_secret,
    } = &actor
    {
        let hash = live
            .identity_hash(&saved.room_id, user_id)
            .await
            .map_err(|_| RoleRefusal::Internal)?;
        let verified = crate::identity::stored_identity_matches(hash.as_deref(), user_secret);
        if !verified {
            return Err(RoleRefusal::Unauthorized);
        }
    }
    let owner = check_owner(live, &saved, &actor)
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
    let mut next = saved.clone();
    set_participant_role(&mut next, target, attempt.role, now_ms()).map_err(
        |error| match error {
            ParticipantRoleError::UnknownParticipant => RoleRefusal::TargetNotInRoom,
            ParticipantRoleError::CannotChangeOwner => RoleRefusal::CannotChangeOwner,
        },
    )?;
    live.save_room_state(&next)
        .await
        .map_err(|_| RoleRefusal::Internal)?;
    if let Some(hub) = hub {
        publish_room_changed(hub, attempt.room_id, &next);
    }
    Ok(next)
}
