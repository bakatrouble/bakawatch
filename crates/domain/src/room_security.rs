//! Room join passwords and the default join role (`PLAN.md` §2.4).
//!
//! Passwords are hashed with argon2id via the `argon2` crate's default
//! parameters (Argon2id, v19), the same crate and parameters as account
//! passwords. Storage is the PHC string plus its B64 salt, kept server-side
//! only in [`RoomSecurity::join_password_hash`] /
//! [`RoomSecurity::join_password_salt`]. Verification uses the crate's
//! constant-time comparison, never a handrolled one.
//!
//! # Authorization boundary
//!
//! Permission checks are **not** done here. The caller (WS dispatch) verifies
//! the caller's room role first — password and default-role changes are
//! owner-only — and only then calls into this module with an already
//! authorized request. These functions mutate the room state unconditionally.
//!
//! Clients never see the hash or salt: send them
//! [`RoomSecurityPublic`] from [`public_projection`], which carries exactly
//! `{joinPasswordEnabled, joinPasswordUpdatedAt, admissionVersion,
//! defaultJoinRole}`.
//!
//! [`RoomSecurity`]: crate::state::RoomSecurity

use argon2::{Argon2, PasswordHasher, PasswordVerifier};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::state::{Role, RoomState};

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
    /// [`crate::ownership::transfer_ownership`], never by role edit.
    #[error("cannot change the owner's role")]
    CannotChangeOwner,
}

/// Hash `password` with argon2id and store the PHC hash plus salt on the
/// room. Enables the join password, stamps `joinPasswordUpdatedAt`, and bumps
/// `admissionVersion`. See the module docs for the authorization boundary.
pub fn set_join_password(
    state: &mut RoomState,
    password: &str,
    now_ms: i64,
) -> Result<(), RoomSecurityError> {
    if password.is_empty() {
        return Err(RoomSecurityError::EmptyPassword);
    }
    let hash = Argon2::default()
        .hash_password(password.as_bytes())
        .map_err(|e| RoomSecurityError::Hash(e.to_string()))?;
    let security = &mut state.room_security;
    security.join_password_salt = hash.salt.map(|salt| salt.to_string());
    security.join_password_hash = Some(hash.to_string());
    security.join_password_enabled = true;
    security.join_password_updated_at = Some(now_ms);
    bump_admission(state, now_ms);
    Ok(())
}

/// Remove the join password: anyone may join without one afterwards.
/// Clears the stored hash and salt, stamps `joinPasswordUpdatedAt`, and bumps
/// `admissionVersion`. See the module docs for the authorization boundary.
pub fn clear_join_password(state: &mut RoomState, now_ms: i64) {
    let security = &mut state.room_security;
    security.join_password_hash = None;
    security.join_password_salt = None;
    security.join_password_enabled = false;
    security.join_password_updated_at = Some(now_ms);
    bump_admission(state, now_ms);
}

/// Set the role newcomers join with. Only guest or moderator are allowed;
/// `owner` is rejected. Bumps `admissionVersion` on success. See the module
/// docs for the authorization boundary.
pub fn set_default_role(
    state: &mut RoomState,
    role: Role,
    now_ms: i64,
) -> Result<(), RoomSecurityError> {
    if role == Role::Owner {
        return Err(RoomSecurityError::InvalidDefaultRole);
    }
    state.room_security.default_join_role = role;
    bump_admission(state, now_ms);
    Ok(())
}

/// Set the role of one participant (`PUT
/// /api/rooms/{id}/participants/{userId}/role`, §2.4).
///
/// The caller must already be authorized (owner-only, enforced by the REST
/// handler before calling here). The target must
/// be a participant of the room, and it must not be the persisted owner:
/// the owner's role is ownership itself, so demotion (or any edit) is
/// rejected with [`ParticipantRoleError::CannotChangeOwner`]. Any valid
/// [`Role`] may be assigned to a non-owner target; the REST handler rejects
/// `owner` as `invalid_payload` before calling here. Touches `updated_at`
/// only; admission and structural revisions are untouched. See the module
/// docs for the authorization boundary.
pub fn set_participant_role(
    state: &mut RoomState,
    target_id: &str,
    role: Role,
    now_ms: i64,
) -> Result<(), ParticipantRoleError> {
    let Some(entry) = state.participants.get_mut(target_id) else {
        return Err(ParticipantRoleError::UnknownParticipant);
    };
    if target_id == state.owner_id {
        return Err(ParticipantRoleError::CannotChangeOwner);
    }
    entry.role = role;
    state.updated_at = now_ms;
    Ok(())
}

/// Set the per-room YouTube IFrame override (SYNC-115): `Some(on/off)`
/// pins the room, `None` clears back to the `YOUTUBE_IFRAME_DEFAULT`
/// server setting. See the module docs for the authorization boundary.
/// Admission is untouched (this is not an admission change); callers still
/// fan out `room:snapshot` so clients learn the effective value.
pub fn set_youtube_iframe(state: &mut RoomState, enabled: Option<bool>, now_ms: i64) {
    state.youtube_iframe = enabled;
    state.updated_at = now_ms;
}

/// Check `given` against the stored PHC hash with the crate's constant-time
/// verify. Returns `false` when no password is set or the hash does not
/// parse. Callers gate on `join_password_enabled` first: a room with the
/// password cleared admits everyone without calling this.
#[must_use]
pub fn verify_join_password(state: &RoomState, given: &str) -> bool {
    let Some(stored) = state.room_security.join_password_hash.as_deref() else {
        return false;
    };
    Argon2::default()
        .verify_password(given.as_bytes(), stored)
        .is_ok()
}

/// The client-facing room-security view: exactly `{joinPasswordEnabled,
/// joinPasswordUpdatedAt, admissionVersion, defaultJoinRole}`. The hash and
/// salt are never included.
/// @openapi
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomSecurityPublic {
    pub join_password_enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub join_password_updated_at: Option<i64>,
    pub admission_version: u64,
    pub default_join_role: Role,
}

/// Build the client-facing projection of the room's security block.
#[must_use]
pub fn public_projection(state: &RoomState) -> RoomSecurityPublic {
    let security = &state.room_security;
    RoomSecurityPublic {
        join_password_enabled: security.join_password_enabled,
        join_password_updated_at: security.join_password_updated_at,
        admission_version: security.admission_version,
        default_join_role: security.default_join_role,
    }
}

/// Bump `admissionVersion` and touch the room's `updated_at`.
///
/// `pub` (not `pub(crate)`) so the monolith's async password-setup path can
/// reuse it; conceptually crate-internal to the domain.
pub fn bump_admission(state: &mut RoomState, now_ms: i64) {
    state.room_security.admission_version = state.room_security.admission_version.saturating_add(1);
    state.updated_at = now_ms;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{OwnerKind, create_room_state};

    fn sample_state() -> RoomState {
        create_room_state("room-1", "owner-1", OwnerKind::User, 1_700_000_000_000)
    }

    #[test]
    fn set_then_verify_true() {
        let mut s = sample_state();
        set_join_password(&mut s, "correct horse battery staple", 100).expect("set");
        assert!(s.room_security.join_password_enabled);
        assert!(verify_join_password(&s, "correct horse battery staple"));
    }

    #[test]
    fn wrong_password_does_not_verify() {
        let mut s = sample_state();
        set_join_password(&mut s, "correct horse battery staple", 100).expect("set");
        assert!(!verify_join_password(&s, "wrong password"));
        assert!(!verify_join_password(&s, ""));
    }

    #[test]
    fn set_rejects_empty_password() {
        let mut s = sample_state();
        assert_eq!(
            set_join_password(&mut s, "", 100),
            Err(RoomSecurityError::EmptyPassword)
        );
        assert!(!s.room_security.join_password_enabled);
    }

    #[test]
    fn clear_disables_password_and_drops_secrets() {
        let mut s = sample_state();
        set_join_password(&mut s, "s3cret", 100).expect("set");
        clear_join_password(&mut s, 200);
        assert!(!s.room_security.join_password_enabled);
        assert_eq!(s.room_security.join_password_hash, None);
        assert_eq!(s.room_security.join_password_salt, None);
        // With the password cleared the room admits everyone; nothing verifies.
        assert!(!verify_join_password(&s, "s3cret"));
    }

    #[test]
    fn youtube_iframe_set_and_clear() {
        let mut s = sample_state();
        assert_eq!(s.youtube_iframe, None);
        set_youtube_iframe(&mut s, Some(true), 100);
        assert_eq!(s.youtube_iframe, Some(true));
        assert_eq!(s.updated_at, 100);
        set_youtube_iframe(&mut s, Some(false), 200);
        assert_eq!(s.youtube_iframe, Some(false));
        set_youtube_iframe(&mut s, None, 300);
        assert_eq!(s.youtube_iframe, None);
        assert_eq!(s.updated_at, 300);
    }

    #[test]
    fn youtube_iframe_leaves_admission_alone() {
        let mut s = sample_state();
        let version = s.room_security.admission_version;
        set_youtube_iframe(&mut s, Some(true), 100);
        assert_eq!(s.room_security.admission_version, version);
    }

    #[test]
    fn public_projection_contains_no_hash_or_salt() {
        let mut s = sample_state();
        set_join_password(&mut s, "s3cret", 100).expect("set");
        let public = public_projection(&s);
        let json = serde_json::to_string(&public).expect("serialize projection");
        for name in [
            "joinPasswordEnabled",
            "joinPasswordUpdatedAt",
            "admissionVersion",
            "defaultJoinRole",
        ] {
            assert!(json.contains(&format!("\"{name}\"")), "missing {name}");
        }
        for leaked in ["hash", "salt", "Hash", "Salt"] {
            assert!(!json.contains(leaked), "secret leaked: {leaked}");
        }
        // ... while the full server-side record does carry the secrets.
        let full = serde_json::to_string(&s.room_security).expect("serialize full");
        assert!(full.contains("joinPasswordHash"));
        assert!(full.contains("joinPasswordSalt"));
    }

    #[test]
    fn default_role_accepts_guest_and_moderator_but_rejects_owner() {
        let mut s = sample_state();
        assert_eq!(s.room_security.default_join_role, Role::Guest);
        set_default_role(&mut s, Role::Moderator, 100).expect("moderator ok");
        assert_eq!(s.room_security.default_join_role, Role::Moderator);
        set_default_role(&mut s, Role::Guest, 101).expect("guest ok");
        assert_eq!(s.room_security.default_join_role, Role::Guest);
        assert_eq!(
            set_default_role(&mut s, Role::Owner, 102),
            Err(RoomSecurityError::InvalidDefaultRole)
        );
        assert_eq!(s.room_security.default_join_role, Role::Guest);
    }

    #[test]
    fn admission_version_increments_on_every_change() {
        let mut s = sample_state();
        let v0 = s.room_security.admission_version;
        set_join_password(&mut s, "s3cret", 100).expect("set");
        assert_eq!(s.room_security.admission_version, v0 + 1);
        set_default_role(&mut s, Role::Moderator, 101).expect("role");
        assert_eq!(s.room_security.admission_version, v0 + 2);
        clear_join_password(&mut s, 102);
        assert_eq!(s.room_security.admission_version, v0 + 3);
    }

    #[test]
    fn join_password_updated_at_changes_on_set_and_clear() {
        let mut s = sample_state();
        assert_eq!(s.room_security.join_password_updated_at, None);
        set_join_password(&mut s, "s3cret", 100).expect("set");
        assert_eq!(s.room_security.join_password_updated_at, Some(100));
        set_join_password(&mut s, "n3w s3cret", 200).expect("re-set");
        assert_eq!(s.room_security.join_password_updated_at, Some(200));
        clear_join_password(&mut s, 300);
        assert_eq!(s.room_security.join_password_updated_at, Some(300));
    }

    #[test]
    fn participant_role_update_guest_to_moderator() {
        use crate::state::{Participant, add_participant};
        let mut s = sample_state();
        add_participant(&mut s, "owner-1", Participant::new(Role::Owner, 10), 11);
        add_participant(&mut s, "guest-1", Participant::new(Role::Guest, 12), 13);
        set_participant_role(&mut s, "guest-1", Role::Moderator, 200).expect("promote");
        assert_eq!(s.participants["guest-1"].role, Role::Moderator);
        assert_eq!(s.updated_at, 200);
        assert_eq!(s.owner_id, "owner-1", "owner fields untouched");
        set_participant_role(&mut s, "guest-1", Role::Guest, 201).expect("demote");
        assert_eq!(s.participants["guest-1"].role, Role::Guest);
    }

    #[test]
    fn participant_role_update_rejects_owner_self_demotion() {
        use crate::state::{Participant, add_participant};
        let mut s = sample_state();
        add_participant(&mut s, "owner-1", Participant::new(Role::Owner, 10), 11);
        assert_eq!(
            set_participant_role(&mut s, "owner-1", Role::Guest, 200),
            Err(ParticipantRoleError::CannotChangeOwner)
        );
        assert_eq!(s.participants["owner-1"].role, Role::Owner);
    }

    #[test]
    fn participant_role_update_rejects_unknown_participant() {
        use crate::state::{Participant, add_participant};
        let mut s = sample_state();
        add_participant(&mut s, "owner-1", Participant::new(Role::Owner, 10), 11);
        assert_eq!(
            set_participant_role(&mut s, "nobody", Role::Moderator, 200),
            Err(ParticipantRoleError::UnknownParticipant)
        );
    }

    #[test]
    fn old_records_without_secrets_still_parse() {
        // Pre-T14 Valkey JSON has no joinPasswordHash/Salt fields.
        let json = serde_json::json!({
            "joinPasswordEnabled": false,
            "admissionVersion": 1,
            "defaultJoinRole": "guest",
        });
        let security: crate::state::RoomSecurity =
            serde_json::from_value(json).expect("old record parses");
        assert_eq!(security.join_password_hash, None);
        assert_eq!(security.join_password_salt, None);
    }
}
