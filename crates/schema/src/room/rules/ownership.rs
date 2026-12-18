//! Owners: every participant whose role is [`Role::Owner`].
//!
//! Owners are equal. The room record holds no single owner field; a user is
//! an owner while its durable role says so. Owner roles are edited through
//! [`RoomState::set_participant_role`](crate::room::RoomState::set_participant_role)
//! (see `rules::security`), which refuses to demote the last owner.
//!
//! A departed owner keeps its role; ownership never changes on its own.

use crate::room::{Role, RoomState};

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
}
