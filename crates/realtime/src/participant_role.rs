//! `PUT /api/rooms/{id}/participants/{userId}/role`: the owner sets a
//! participant's role. Identity is the session account or the anonymous pair
//! (proven against the stored secret); only the owner may change roles.

use std::future::Future;

use bakasync_domain::caller::Caller;
use bakasync_domain::room_security::{ParticipantRoleError, set_participant_role};
use bakasync_domain::state::{Role, RoomState, now_ms};
use bakasync_store::RoomRegistry;

use crate::delete::check_owner;
use crate::delete_store::DeleteStore;
use crate::hub::RoomHub;
use crate::hub::changes::publish_room_changed;
use crate::store::SaveRoomState;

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
pub async fn set_role<S, F>(
    rooms: &S,
    hub: Option<&RoomHub>,
    attempt: RoleAttempt<'_, F>,
) -> Result<RoomState, RoleRefusal>
where
    S: DeleteStore + RoomRegistry + SaveRoomState,
    F: Future<Output = Result<Option<Caller>, ()>>,
{
    let saved = match rooms.find_room(attempt.room_id).await {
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
        let verified = rooms
            .identity_matches(&saved.room_id, user_id, user_secret)
            .await
            .map_err(|_| RoleRefusal::Internal)?;
        if !verified {
            return Err(RoleRefusal::Unauthorized);
        }
    }
    let owner = check_owner(rooms, &saved, &actor)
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
    rooms
        .save_room_state(&next)
        .await
        .map_err(|_| RoleRefusal::Internal)?;
    if let Some(hub) = hub {
        publish_room_changed(hub, attempt.room_id, &next);
    }
    Ok(next)
}
