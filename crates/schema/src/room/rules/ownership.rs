//! Owners: every participant whose role is [`Role::Owner`].
//!
//! Owners are equal. The room record holds no single owner field; a user is
//! an owner while its durable role says so. Owner roles are edited through
//! [`RoomState::set_participant_role`](crate::room::RoomState::set_participant_role)
//! (see `rules::security`), which refuses to demote the last owner.
//!
//! A departed owner keeps its role. When no connected owner remains while
//! participants are still connected, [`RoomState::promote_successor`] gives
//! the owner role to the oldest connected moderator, then the oldest
//! connected guest.

use std::cmp::Ordering;

use crate::instant::from_unix_millis;
use crate::room::action_detail::{ActionLogDetail, ParticipantTargetDetail};
use crate::room::{ActionLogEntry, Participant, Role, RoomState};

impl RoomState {
    /// Every user id holding the owner role, sorted.
    #[must_use]
    pub fn owner_ids(&self) -> Vec<String> {
        let mut owners: Vec<String> = self
            .participants
            .iter()
            .filter(|(_, p)| p.role == Role::Owner)
            .map(|(id, _)| id.clone())
            .collect();
        owners.sort();
        owners
    }

    /// Number of users holding the owner role, connected or not.
    #[must_use]
    pub fn owner_count(&self) -> usize {
        self.participants
            .values()
            .filter(|p| p.role == Role::Owner)
            .count()
    }

    /// `true` when `user_id` holds the owner role.
    #[must_use]
    pub fn is_owner(&self, user_id: &str) -> bool {
        self.participants
            .get(user_id)
            .is_some_and(|p| p.role == Role::Owner)
    }

    /// `true` when an owner has a socket in the room.
    #[must_use]
    pub fn has_connected_owner(&self) -> bool {
        self.participants
            .values()
            .any(|p| p.role == Role::Owner && p.is_connected())
    }

    /// When no connected owner remains, give the owner role to the successor
    /// picked by [`Self::successor_candidate`] and log it. Returns the
    /// promoted user id, or `None` when an owner is connected or no connected
    /// participant can take the role.
    pub fn promote_successor(&mut self, now_ms: i64, action_log_limit: usize) -> Option<String> {
        if self.has_connected_owner() {
            return None;
        }
        let next = self.successor_candidate()?;
        if let Some(entry) = self.participants.get_mut(&next) {
            entry.role = Role::Owner;
        }
        self.updated_at = from_unix_millis(now_ms);
        self.generation = self.generation.saturating_add(1);
        self.append_action_log(
            ActionLogEntry::with_detail(
                ActionLogDetail::ParticipantRole(ParticipantTargetDetail {
                    target_id: next.clone(),
                    role: Role::Owner,
                }),
                None,
                from_unix_millis(now_ms),
            ),
            action_log_limit,
        );
        Some(next)
    }

    /// The connected moderator who joined first, else the connected guest
    /// who joined first. Ties break on user id.
    #[must_use]
    pub fn successor_candidate(&self) -> Option<String> {
        self.oldest_connected(Role::Moderator)
            .or_else(|| self.oldest_connected(Role::Guest))
    }

    fn oldest_connected(&self, role: Role) -> Option<String> {
        self.participants
            .iter()
            .filter(|(_, p)| p.role == role && p.is_connected())
            .min_by(|a, b| join_order(a.0, a.1, b.0, b.1))
            .map(|(id, _)| id.clone())
    }
}

/// Earliest join first, user id as the tie breaker.
fn join_order(a_id: &str, a: &Participant, b_id: &str, b: &Participant) -> Ordering {
    a.connected_at
        .cmp(&b.connected_at)
        .then_with(|| a_id.cmp(b_id))
}
