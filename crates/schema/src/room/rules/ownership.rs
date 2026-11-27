//! Persisted ownership: the only path that changes a room's owner.
//!
//! Ownership lives in the room record and moves to the earliest connected
//! moderator, then the earliest connected guest, on prune/cleanup — never
//! on transient disconnect, never derived from presence.
//! [`transfer_ownership`] rewrites the owner fields and appends the
//! action-log entry in one mutation so callers persist a single record.

use crate::instant::from_unix_millis;

use crate::room::action_detail::TransferReason;
use crate::room::rules::actionlog::transfer_detail;
use crate::room::{ActionLogEntry, OwnerKind, Role, RoomState};

/// Action-log action recorded for every ownership change.
pub const OWNERSHIP_TRANSFERRED_ACTION: &str = "ownership.transferred";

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
    let Some(next) = state.prune_successor() else {
        return Ok(None);
    };
    let kind = resolver.resolve_owner_kind(&next).await?;
    state.transfer_ownership(&next, kind, TransferReason::Prune, now_ms, action_log_limit);
    Ok(Some(next))
}

impl RoomState {
    /// Rewrite the persisted owner fields and log the transfer, with its
    /// [`TransferReason`], in one mutation.
    ///
    /// Also promotes the new owner's participant entry to [`Role::Owner`] when
    /// present; every other participant entry is untouched. The previous owner's
    /// entry (if still present) keeps whatever role it has — demotion is a
    /// separate role-change op, not implied here.
    pub fn transfer_ownership(
        &mut self,
        new_owner_id: &str,
        new_owner_kind: OwnerKind,
        reason: TransferReason,
        now_ms: i64,
        action_log_limit: usize,
    ) {
        let previous_owner_id = std::mem::replace(&mut self.owner_id, new_owner_id.to_owned());
        self.owner_kind = new_owner_kind;
        self.owner_updated_at = from_unix_millis(now_ms);
        self.updated_at = from_unix_millis(now_ms);
        self.generation = self.generation.saturating_add(1);

        if let Some(entry) = self.participants.get_mut(new_owner_id) {
            entry.role = Role::Owner;
        }

        self.append_action_log(
            ActionLogEntry::with_detail(
                transfer_detail(&previous_owner_id, new_owner_id, Some(reason)),
                Some(new_owner_id),
                from_unix_millis(now_ms),
            ),
            action_log_limit,
        );
    }
}

impl RoomState {
    /// Pick the prune successor: earliest connected moderator first, then
    /// earliest connected guest. The current owner never succeeds itself.
    /// Returns `None` when no other participant can take ownership.
    #[must_use]
    pub fn prune_successor(&self) -> Option<String> {
        let mut moderators: Vec<(&String, _)> = self
            .participants
            .iter()
            .filter(|(id, p)| id.as_str() != self.owner_id && p.role == Role::Moderator)
            .collect();
        moderators.sort_by_key(|(_, p)| p.connected_at);
        if let Some((id, _)) = moderators.first() {
            return Some((*id).clone());
        }

        let mut guests: Vec<(&String, _)> = self
            .participants
            .iter()
            .filter(|(id, p)| id.as_str() != self.owner_id && p.role == Role::Guest)
            .collect();
        guests.sort_by_key(|(_, p)| p.connected_at);
        guests.first().map(|(id, _)| (*id).clone())
    }
}
