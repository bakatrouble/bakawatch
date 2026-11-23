//! The HTTP room-deletion request: resolve the actor, check owner or admin,
//! check the confirm slug, delete, and tell the room's sockets. The api maps
//! the outcome to a status code.

use std::future::Future;

use bakawatch_schema::room::caller::Caller;
use bakawatch_schema::shared::FanoutEvent;
use bakawatch_store::{AuditLog, RoomRegistry};

use super::{DeleteError, check_owner, confirm_matches, delete_room, is_site_admin};
use crate::dispatch::s2c::room_deleted_event;
use crate::hub::RoomHub;
use bakawatch_store::seams::DeleteStore;

/// Why a deletion request was refused or failed.
#[derive(Debug, PartialEq, Eq)]
pub enum RequestError {
    /// No room with that id.
    NotFound,
    /// Neither the owner nor a site admin, or no identity was given.
    Forbidden,
    /// The confirm value is not the room slug.
    ConfirmMismatch,
    /// A store or session-backend failure (fail closed).
    Internal,
}

/// One deletion request as the api received it.
pub struct DeleteAttempt<'a, F> {
    /// Room to delete.
    pub room_id: &'a str,
    /// The confirm value from the body.
    pub confirm: &'a str,
    /// The session's account, resolved lazily: it runs only after the room
    /// lookup, so a missing room stays `NotFound`. `Err` is a backend failure.
    pub session_actor: F,
    /// The anonymous `(userId, userSecret)` pair from the body, if sent.
    pub anonymous: Option<(&'a str, &'a str)>,
}

/// Run a deletion request. `hub` is the live engine when sockets are served;
/// member sockets then get `room:deleted` and leave the registry.
///
/// # Errors
/// [`RequestError`] for the refusal or failure the api maps to a status.
pub async fn request_delete<L, R, A, F>(
    live: &L,
    rooms: &R,
    audit: &A,
    hub: Option<&RoomHub>,
    attempt: DeleteAttempt<'_, F>,
) -> Result<(), RequestError>
where
    L: DeleteStore,
    R: RoomRegistry,
    A: AuditLog,
    F: Future<Output = Result<Option<Caller>, ()>>,
{
    let saved = match live.load_state(attempt.room_id).await {
        Ok(Some(saved)) => saved,
        Ok(None) => return Err(RequestError::NotFound),
        Err(_) => return Err(RequestError::Internal),
    };
    let session = attempt
        .session_actor
        .await
        .map_err(|()| RequestError::Internal)?;
    let actor = match session {
        Some(caller) => caller,
        None => match attempt.anonymous {
            Some((id, secret)) if !id.trim().is_empty() && !secret.is_empty() => {
                Caller::Anonymous {
                    user_id: id.to_owned(),
                    user_secret: secret.to_owned(),
                }
            }
            _ => return Err(RequestError::Forbidden),
        },
    };
    let owner = check_owner(live, &saved, &actor)
        .await
        .map_err(|_| RequestError::Internal)?;
    if !owner && !is_site_admin(&actor) {
        return Err(RequestError::Forbidden);
    }
    if !confirm_matches(&saved, attempt.confirm) {
        return Err(RequestError::ConfirmMismatch);
    }
    match delete_room(live, rooms, audit, attempt.room_id, &actor).await {
        Ok(_) => {
            if let Some(hub) = hub {
                hub.fanout().publish(FanoutEvent::room(
                    attempt.room_id,
                    room_deleted_event(attempt.room_id),
                ));
                hub.registry().remove_room(attempt.room_id).await;
            }
            Ok(())
        }
        Err(DeleteError::NotFound) => Err(RequestError::NotFound),
        Err(DeleteError::Forbidden) => Err(RequestError::Forbidden),
        Err(DeleteError::Store(_)) => Err(RequestError::Internal),
    }
}
