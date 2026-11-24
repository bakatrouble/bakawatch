//! Shared identity step for moderation REST calls (role change, kick).
//!
//! The caller is the session account, or the anonymous `userId + userSecret`
//! pair from the body. An anonymous pair is proven against the stored
//! identity hash before any role decision is trusted: without that, anyone
//! knowing a public participant id could send any secret and inherit its
//! role.

use std::future::Future;

use crate::identity::stored_identity_matches;
use bakawatch_schema::room::RoomState;
use bakawatch_schema::room::caller::Caller;
use bakawatch_store::Store;

/// Why the caller's identity was not accepted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActorError {
    /// No session and no usable anonymous pair.
    Forbidden,
    /// Anonymous secret mismatch.
    Unauthorized,
    /// A store or session-backend failure.
    Internal,
}

/// Resolve the moderation caller for `saved`.
///
/// `session_actor` is awaited after the room lookup, so a missing room stays
/// a room error for the caller to report. `anonymous` is the body pair.
///
/// # Errors
/// [`ActorError`] when no identity is present, the pair does not verify, or
/// a backend read fails.
pub async fn resolve_actor<F>(
    store: &Store,
    saved: &RoomState,
    session_actor: F,
    anonymous: Option<(&str, &str)>,
) -> Result<Caller, ActorError>
where
    F: Future<Output = Result<Option<Caller>, ()>>,
{
    let session = session_actor.await.map_err(|()| ActorError::Internal)?;
    let actor = match session {
        Some(caller) => caller,
        None => match anonymous {
            Some((id, secret)) if !id.trim().is_empty() && !secret.is_empty() => {
                Caller::Anonymous {
                    user_id: id.to_owned(),
                    user_secret: secret.to_owned(),
                }
            }
            _ => return Err(ActorError::Forbidden),
        },
    };
    if let Caller::Anonymous {
        user_id,
        user_secret,
    } = &actor
    {
        let hash = store
            .live
            .identity_hash(&saved.room_id, user_id)
            .await
            .map_err(|_| ActorError::Internal)?;
        if !stored_identity_matches(hash.as_deref(), user_secret) {
            return Err(ActorError::Unauthorized);
        }
    }
    Ok(actor)
}
