//! Room join passwords and the default join role.
//!
//! Passwords are hashed and verified in `bakawatch_realtime::identity::argon` (argon2id).
//! This module stores the PHC string plus its salt, kept server-side only in
//! [`RoomSecurity::join_password_hash`] / [`RoomSecurity::join_password_salt`].
//!
//! # Authorization boundary
//!
//! Permission checks are **not** done here. The caller (WS dispatch) verifies
//! the caller's room role first — password and default-role changes are
//! owner-only — and only then calls into this module with an already
//! authorized request. These functions mutate the room state unconditionally.
//!
//! Clients never see the hash or salt: send them
//! [`RoomSecurityPublic`] from `RoomSecurityPublic::from(&RoomState)`, which carries exactly
//! `{joinPasswordEnabled, joinPasswordUpdatedAt, admissionVersion,
//! defaultJoinRole}`.
//!
//! [`RoomSecurity`]: crate::room::RoomSecurity

use crate::instant::from_unix_millis;
use thiserror::Error;

use crate::room::{Role, RoomState};

/// Errors from room-security mutations.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum RoomSecurityError {
    /// The argon2id hash or verify step failed.
    #[error("password hashing failed: {0}")]
    Hash(String),
    /// An empty join password was supplied.
    #[error("join password must not be empty")]
    EmptyPassword,
    /// `owner` is not a valid default join role (guest or moderator only).
    #[error("default join role must be guest or moderator, not owner")]
    InvalidDefaultRole,
}

/// Errors from participant role changes ([`set_participant_role`]).
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ParticipantRoleError {
    /// The target is not a participant of the room (WS `target_not_in_room`).
    #[error("target is not a participant of the room")]
    UnknownParticipant,
    /// The target is the persisted room owner, whose role is ownership
    /// itself (WS `cannot_change_owner`). Ownership moves only via
    /// [`crate::room::rules::ownership::transfer_ownership`], never by role edit.
    #[error("cannot change the owner's role")]
    CannotChangeOwner,
}

impl RoomState {
    /// Store a hashed join password on the room. The PHC hash and salt come from
    /// the caller, which hashes with argon2id (see `bakawatch_realtime::identity::argon`).
    /// Enables the join password, stamps `joinPasswordUpdatedAt`, and bumps
    /// `admissionVersion`. See the module docs for the authorization boundary.
    pub fn apply_join_password(&mut self, phc_hash: String, salt: Option<String>, now_ms: i64) {
        let security = &mut self.room_security;
        security.join_password_salt = salt;
        security.join_password_hash = Some(phc_hash);
        security.join_password_enabled = true;
        security.join_password_updated_at = Some(from_unix_millis(now_ms));
        self.bump_admission(now_ms);
    }
}

impl RoomState {
    /// Remove the join password: anyone may join without one afterwards.
    /// Clears the stored hash and salt, stamps `joinPasswordUpdatedAt`, and bumps
    /// `admissionVersion`. See the module docs for the authorization boundary.
    pub fn clear_join_password(&mut self, now_ms: i64) {
        let security = &mut self.room_security;
        security.join_password_hash = None;
        security.join_password_salt = None;
        security.join_password_enabled = false;
        security.join_password_updated_at = Some(from_unix_millis(now_ms));
        self.bump_admission(now_ms);
    }
}

impl RoomState {
    /// Set the role newcomers join with. Only guest or moderator are allowed;
    /// `owner` is rejected. Bumps `admissionVersion` on success. See the module
    /// docs for the authorization boundary.
    pub fn set_default_role(&mut self, role: Role, now_ms: i64) -> Result<(), RoomSecurityError> {
        if role == Role::Owner {
            return Err(RoomSecurityError::InvalidDefaultRole);
        }
        self.room_security.default_join_role = role;
        self.bump_admission(now_ms);
        Ok(())
    }
}

impl RoomState {
    /// Set the role of one participant (`PUT
    /// /api/rooms/{id}/participants/{userId}/role`).
    ///
    /// The caller must already be authorized (owner-only, enforced by the REST
    /// handler before calling here). The target must
    /// be a participant of the room, and it must not be the persisted owner:
    /// the owner's role is ownership itself, so demotion (or any edit) is
    /// rejected with [`ParticipantRoleError::CannotChangeOwner`]. Any valid
    /// [`Role`] may be assigned to a non-owner target; the REST handler rejects
    /// `owner` as `invalid_payload` before calling here. Touches `updated_at`
    /// only; the admission view is untouched. See the module
    /// docs for the authorization boundary.
    pub fn set_participant_role(
        &mut self,
        target_id: &str,
        role: Role,
        now_ms: i64,
    ) -> Result<(), ParticipantRoleError> {
        let Some(entry) = self.participants.get_mut(target_id) else {
            return Err(ParticipantRoleError::UnknownParticipant);
        };
        if target_id == self.owner_id {
            return Err(ParticipantRoleError::CannotChangeOwner);
        }
        entry.role = role;
        self.updated_at = from_unix_millis(now_ms);
        Ok(())
    }
}

impl RoomState {
    /// Set the per-room YouTube IFrame override: `Some(on/off)`
    /// pins the room, `None` clears back to the `YOUTUBE_IFRAME_DEFAULT`
    /// server setting. See the module docs for the authorization boundary.
    /// Admission is untouched (this is not an admission change); callers still
    /// fan out `room:snapshot` so clients learn the effective value.
    pub fn set_youtube_iframe(&mut self, enabled: Option<bool>, now_ms: i64) {
        self.youtube_iframe = enabled;
        self.updated_at = from_unix_millis(now_ms);
    }
}

impl RoomState {
    /// Bump `admissionVersion` and touch the room's `updated_at`.
    ///
    /// `pub` (not `pub(crate)`) so the async password-setup path in `bakawatch-ws`
    /// (`identity::argon`) can reuse it; conceptually crate-internal to the domain.
    pub fn bump_admission(&mut self, now_ms: i64) {
        self.room_security.admission_version =
            self.room_security.admission_version.saturating_add(1);
        self.updated_at = from_unix_millis(now_ms);
    }
}
