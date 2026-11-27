use std::future::Future;

use bakawatch_schema::room::caller::Caller;
use bakawatch_schema::room::{Role, RoomState};

use crate::dispatch::join::SessionKind;
use bakawatch_schema::room::rules::gate::can_mutate;
use bakawatch_store::Store;

use super::PlaylistRestError;

/// Resolved caller plus room role for one playlist mutation request.
#[derive(Debug)]
pub struct PlaylistAccess {
    /// Who is asking (session account or verified anonymous pair).
    pub caller: Caller,
    /// The caller's room role (owner by id match, else stored participant
    /// role, else the room's default join role).
    pub role: Role,
}

/// Why [`authorize_playlist_mutation`] refused: the small error value the
/// REST handlers render as an RFC 9457 problem (a `Result<_, Response>`
/// would trip `result_large_err`: `Response` is ≥128 bytes).
#[derive(Debug, PartialEq, Eq)]
pub enum AuthDeny {
    /// The store failed; handlers answer `500 internal_error`.
    Internal,
    /// The caller may not mutate; handlers answer `403 unauthorized` with
    /// this detail.
    Unauthorized(&'static str),
}

/// Authorize one playlist mutation against `state`.
///
/// Resolution order mirrors the room-deletion REST path: the session account
/// wins when present, otherwise the body pair must be non-blank. Anonymous
/// pairs verify against the stored hash (fail-closed); unknown rooms are the
/// caller's problem to report, so this takes the already-loaded `state` and
/// only answers auth questions. Guests (and outsiders, who read as the
/// default join role) get `403 unauthorized`; store failures get `500
/// internal_error`.
pub async fn authorize_playlist_mutation<F>(
    store: &Store,
    session_actor: F,
    state: &RoomState,
    user_id: Option<&str>,
    user_secret: Option<&str>,
) -> Result<PlaylistAccess, AuthDeny>
where
    F: Future<Output = Result<Option<Caller>, ()>>,
{
    let account = session_actor.await.map_err(|()| AuthDeny::Internal)?;
    let actor: Caller = match account {
        Some(caller) => caller,
        None => match (user_id, user_secret) {
            (Some(id), Some(secret)) if !id.trim().is_empty() && !secret.is_empty() => {
                Caller::Anonymous {
                    user_id: id.to_owned(),
                    user_secret: secret.to_owned(),
                }
            }
            _ => {
                return Err(AuthDeny::denied(
                    "authentication required: log in or provide the anonymous identity pair",
                ));
            }
        },
    };
    // Anonymous callers prove the pair against the stored hash, the
    // same check the room-deletion path runs for anonymous owners — but for
    // every participant here, not just the owner. First-seen identities are
    // minted by `room:join`; REST only verifies, never stores.
    if let Caller::Anonymous {
        user_id,
        user_secret,
    } = &actor
        && !{
            let hash = store
                .live
                .identity_hash(&state.room_id, user_id)
                .await
                .map_err(|_| AuthDeny::Internal)?;
            crate::identity::stored_identity_matches(hash.as_deref(), user_secret)
        }
    {
        return Err(AuthDeny::denied(
            "anonymous identity does not match this room",
        ));
    }
    // Room role: owner by id match, else the stored participant row the join
    // and role-update paths persist, else the room's default join role (what
    // a joined socket without a stored row would gate as). The final call is
    // the shared gate decision, not a copy of it.
    let role = if actor.user_id() == state.owner_id {
        Role::Owner
    } else {
        state
            .participants
            .get(actor.user_id())
            .map_or(state.room_security.default_join_role, |participant| {
                participant.role
            })
    };
    if !can_mutate(SessionKind::Room, role) {
        return Err(AuthDeny::denied(
            "owner or moderator role required for playlist mutations",
        ));
    }
    Ok(PlaylistAccess {
        caller: actor,
        role,
    })
}

/// Load the room (404/500) and authorize the mutation (403/500). Returns the
/// working state plus the resolved caller.
pub async fn load_and_authorize<F>(
    store: &Store,
    session_actor: F,
    room_id: &str,
    user_id: Option<&str>,
    user_secret: Option<&str>,
) -> Result<(RoomState, PlaylistAccess), PlaylistRestError>
where
    F: Future<Output = Result<Option<Caller>, ()>>,
{
    let state = store
        .live
        .get_state(room_id)
        .await
        .map_err(|_| PlaylistRestError::Internal)?
        .ok_or(PlaylistRestError::RoomNotFound)?;
    let access =
        authorize_playlist_mutation(store, session_actor, &state, user_id, user_secret).await?;
    Ok((state, access))
}

impl AuthDeny {
    fn denied(detail: &'static str) -> Self {
        AuthDeny::Unauthorized(detail)
    }
}
