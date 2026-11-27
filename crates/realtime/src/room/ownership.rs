//! Persisted ownership: the only path that changes a room's owner.
//!
//! Ownership lives in the room record and moves to the earliest connected
//! moderator, then the earliest connected guest, on prune/cleanup — never
//! on transient disconnect, never derived from presence.
//! [`transfer_ownership`] rewrites the owner fields and appends the
//! action-log entry in one mutation so callers persist a single record.

use bakawatch_schema::instant::from_unix_millis;
use serde_json::json;

use crate::room::state::append_action_log;
use bakawatch_schema::room::{ActionLogEntry, OwnerKind, Role, RoomState};

/// Action-log action recorded for every ownership change.
pub const OWNERSHIP_TRANSFERRED_ACTION: &str = "ownership.transferred";

/// Rewrite the persisted owner fields and log the transfer in one mutation.
///
/// Also promotes the new owner's participant entry to [`Role::Owner`] when
/// present; every other participant entry is untouched. The previous owner's
/// entry (if still present) keeps whatever role it has — demotion is a
/// separate role-change op, not implied here.
pub fn transfer_ownership(
    state: &mut RoomState,
    new_owner_id: &str,
    new_owner_kind: OwnerKind,
    now_ms: i64,
    action_log_limit: usize,
) {
    let previous_owner_id = std::mem::replace(&mut state.owner_id, new_owner_id.to_owned());
    state.owner_kind = new_owner_kind;
    state.owner_updated_at = from_unix_millis(now_ms);
    state.updated_at = from_unix_millis(now_ms);
    state.generation = state.generation.saturating_add(1);

    if let Some(entry) = state.participants.get_mut(new_owner_id) {
        entry.role = Role::Owner;
    }

    append_action_log(
        state,
        ActionLogEntry {
            action: OWNERSHIP_TRANSFERRED_ACTION.to_owned(),
            actor_id: Some(new_owner_id.to_owned()),
            at: from_unix_millis(now_ms),
            detail: Some(json!({
                "previousOwnerId": previous_owner_id,
                "newOwnerId": new_owner_id,
            })),
        },
        action_log_limit,
    );
}

/// Pick the prune successor: earliest connected moderator first, then
/// earliest connected guest. The current owner never succeeds itself.
/// Returns `None` when no other participant can take ownership.
#[must_use]
pub fn prune_successor(state: &RoomState) -> Option<String> {
    let mut moderators: Vec<(&String, _)> = state
        .participants
        .iter()
        .filter(|(id, p)| id.as_str() != state.owner_id && p.role == Role::Moderator)
        .collect();
    moderators.sort_by_key(|(_, p)| p.connected_at);
    if let Some((id, _)) = moderators.first() {
        return Some((*id).clone());
    }

    let mut guests: Vec<(&String, _)> = state
        .participants
        .iter()
        .filter(|(id, p)| id.as_str() != state.owner_id && p.role == Role::Guest)
        .collect();
    guests.sort_by_key(|(_, p)| p.connected_at);
    guests.first().map(|(id, _)| (*id).clone())
}

/// Resolves a participant identity to its [`OwnerKind`] from the accounts
/// schema: an identity with a `user:{uid}` row is a user, otherwise
/// anonymous. Kept as a trait so tests use a fake and production reads
/// Valkey through the store (`room::store`).
pub trait OwnerKindResolver {
    /// Lookup failure type.
    type Error;

    /// Resolve `user_id` to its owner kind.
    fn resolve_owner_kind(
        &self,
        user_id: &str,
    ) -> impl std::future::Future<Output = Result<OwnerKind, Self::Error>> + Send;
}

/// Run the prune succession: transfer to [`prune_successor`] when there is
/// one, resolving the successor's [`OwnerKind`] through `resolver`.
/// Returns the new owner's id, or `None` when nothing changed.
pub async fn transfer_ownership_on_prune<R: OwnerKindResolver>(
    state: &mut RoomState,
    resolver: &R,
    now_ms: i64,
    action_log_limit: usize,
) -> Result<Option<String>, R::Error> {
    let Some(next) = prune_successor(state) else {
        return Ok(None);
    };
    let kind = resolver.resolve_owner_kind(&next).await?;
    transfer_ownership(state, &next, kind, now_ms, action_log_limit);
    Ok(Some(next))
}
