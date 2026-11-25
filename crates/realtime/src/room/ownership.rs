//! Persisted ownership: the only path that changes a room's owner.
//!
//! Ownership lives in the room record and moves to the earliest connected
//! moderator, then the earliest connected guest, on prune/cleanup — never
//! on transient disconnect, never derived from presence.
//! [`transfer_ownership`] rewrites the owner fields and appends the
//! action-log entry in one mutation so callers persist a single record.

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
    state.owner_updated_at = now_ms;
    state.updated_at = now_ms;
    state.generation = state.generation.saturating_add(1);

    if let Some(entry) = state.participants.get_mut(new_owner_id) {
        entry.role = Role::Owner;
    }

    append_action_log(
        state,
        ActionLogEntry {
            action: OWNERSHIP_TRANSFERRED_ACTION.to_owned(),
            actor_id: Some(new_owner_id.to_owned()),
            at: now_ms,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::room::state::add_participant;
    use bakawatch_schema::room::{Participant, create_room_state};

    fn rigged_state() -> RoomState {
        let mut s = create_room_state("r1", "owner", OwnerKind::User, 1000);
        add_participant(&mut s, "owner", Participant::new(Role::Owner, 10), 1001);
        add_participant(
            &mut s,
            "late-mod",
            Participant::new(Role::Moderator, 30),
            1002,
        );
        add_participant(
            &mut s,
            "early-mod",
            Participant::new(Role::Moderator, 20),
            1003,
        );
        add_participant(
            &mut s,
            "early-guest",
            Participant::new(Role::Guest, 5),
            1004,
        );
        s
    }

    #[test]
    fn prune_prefers_earliest_moderator_over_earlier_guest() {
        let s = rigged_state();
        assert_eq!(prune_successor(&s).as_deref(), Some("early-mod"));
    }

    #[test]
    fn prune_falls_back_to_earliest_guest() {
        let mut s = rigged_state();
        s.participants.remove("early-mod");
        s.participants.remove("late-mod");
        assert_eq!(prune_successor(&s).as_deref(), Some("early-guest"));
    }

    #[test]
    fn prune_returns_none_without_candidates() {
        let mut s = create_room_state("r1", "owner", OwnerKind::User, 1000);
        assert_eq!(prune_successor(&s), None);
        add_participant(&mut s, "owner", Participant::new(Role::Owner, 10), 1001);
        assert_eq!(prune_successor(&s), None);
    }

    #[test]
    fn transfer_rewrites_owner_and_logs_in_one_update() {
        let mut s = rigged_state();
        let log_len = s.action_log.len();
        transfer_ownership(&mut s, "early-mod", OwnerKind::Anonymous, 2000, 500);

        assert_eq!(s.owner_id, "early-mod");
        assert_eq!(s.owner_kind, OwnerKind::Anonymous);
        assert_eq!(s.owner_updated_at, 2000);
        assert_eq!(s.creator.id, "owner", "creator is audit, not owner");
        assert_eq!(s.participants["early-mod"].role, Role::Owner);
        assert_eq!(s.participants["late-mod"].role, Role::Moderator);
        assert_eq!(s.action_log.len(), log_len + 1);
        let entry = s.action_log.last().expect("log entry");
        assert_eq!(entry.action, OWNERSHIP_TRANSFERRED_ACTION);
        assert_eq!(entry.actor_id.as_deref(), Some("early-mod"));
    }

    /// Fake accounts schema: only `early-mod` has a `user:{uid}` row.
    struct FakeResolver;
    #[allow(
        clippy::unused_async_trait_impl,
        reason = "fake resolver for an async trait; nothing to await."
    )]
    impl OwnerKindResolver for FakeResolver {
        type Error = std::convert::Infallible;
        async fn resolve_owner_kind(&self, user_id: &str) -> Result<OwnerKind, Self::Error> {
            Ok(if user_id == "early-mod" {
                OwnerKind::User
            } else {
                OwnerKind::Anonymous
            })
        }
    }

    #[tokio::test]
    async fn transfer_on_prune_resolves_kind_through_resolver() {
        let mut s = rigged_state();
        let next = transfer_ownership_on_prune(&mut s, &FakeResolver, 3000, 500)
            .await
            .expect("resolver cannot fail");
        assert_eq!(next.as_deref(), Some("early-mod"));
        assert_eq!(s.owner_id, "early-mod");
        assert_eq!(s.owner_kind, OwnerKind::User);
    }

    #[tokio::test]
    async fn transfer_on_prune_marks_guest_successor_anonymous() {
        let mut s = rigged_state();
        s.participants.remove("early-mod");
        s.participants.remove("late-mod");
        let next = transfer_ownership_on_prune(&mut s, &FakeResolver, 3000, 500)
            .await
            .expect("resolver cannot fail");
        assert_eq!(next.as_deref(), Some("early-guest"));
        assert_eq!(s.owner_kind, OwnerKind::Anonymous);
    }

    #[tokio::test]
    async fn transfer_on_prune_without_candidates_changes_nothing() {
        let mut s = create_room_state("r1", "owner", OwnerKind::User, 1000);
        let next = transfer_ownership_on_prune(&mut s, &FakeResolver, 3000, 500)
            .await
            .expect("resolver cannot fail");
        assert_eq!(next, None);
        assert_eq!(s.owner_id, "owner");
        assert_eq!(
            s.action_log,
            [] as [bakawatch_schema::room::ActionLogEntry; 0]
        );
    }

    #[test]
    fn transient_disconnect_without_prune_keeps_owner() {
        // Removing the owner's presence entry must not move ownership;
        // only an explicit transfer does.
        let mut s = rigged_state();
        s.participants.remove("owner");
        assert_eq!(s.owner_id, "owner");
        assert_eq!(s.owner_kind, OwnerKind::User);
    }
}
