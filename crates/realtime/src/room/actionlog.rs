//! Action-log helpers (ticket T13).
//!
//! [`bakawatch_schema::room::ActionLogEntry`] and [`crate::room::state::append_action_log`]
//! (from T05) are the persisted shape and stay untouched. This module adds:
//! - [`action_log_limit`]: converts the configured `ROOM_ACTION_LOG_LIMIT`
//!   value (passed in, never re-read from env) to the `usize` the append
//!   helpers take, clamped to the config range `1..=1000`.
//! - [`bakawatch_schema::room::action_detail::TransferReason`]: why ownership
//!   moved (`prune`, `cleanup`, `join-missing`).
//! - [`transfer_entry_with_reason`] / [`record_ownership_transfer`]:
//!   constructors that include old owner id, new owner id, and reason.
//! - the `room:snapshot` `actionLog` view: [`crate::dispatch::snapshot`]
//!   builds it with [`bakawatch_schema::room::action_log_newest_first`]
//!   (newest entry first).

use bakawatch_schema::instant::from_unix_millis;
use bakawatch_schema::room::action_detail::{
    ActionLogDetail, OwnershipTransferredDetail, ParticipantTargetDetail, TransferReason,
};
use bakawatch_schema::room::{ActionLogEntry, Role, RoomState};

use crate::room::state::append_action_log;

/// Convert the configured `ROOM_ACTION_LOG_LIMIT` value into the `usize`
/// bound the append helpers take.
///
/// The value is passed in (clap already applied flag > env > default);
/// this never reads the environment. Clamped to `1..=1000` (the clap
/// range in `config::serve`), so `0` becomes `1` and huge values cap out.
#[must_use]
pub fn action_log_limit(configured_limit: u32) -> usize {
    configured_limit.clamp(1, 1000) as usize
}

/// Append an entry using the configured limit value directly.
pub fn append_with_limit(state: &mut RoomState, entry: ActionLogEntry, configured_limit: u32) {
    append_action_log(state, entry, action_log_limit(configured_limit));
}

/// Detail for an ownership transfer: old id, new id, reason.
///
/// Keys `previousOwnerId` / `newOwnerId` match the T05 entry for cross-version
/// agreement; `reason` is the T13 addition.
#[must_use]
pub fn transfer_detail(
    old_owner_id: &str,
    new_owner_id: &str,
    reason: Option<TransferReason>,
) -> ActionLogDetail {
    ActionLogDetail::OwnershipTransferred(OwnershipTransferredDetail {
        previous_owner_id: old_owner_id.to_owned(),
        new_owner_id: new_owner_id.to_owned(),
        reason,
    })
}

/// Action-log entry for a kick (`participant.kick`): the acting user, and the
/// target id with the role it held when it was removed.
#[must_use]
pub fn participant_kick_entry(
    actor_id: &str,
    target_id: &str,
    role: Role,
    at: i64,
) -> ActionLogEntry {
    ActionLogEntry::with_detail(
        ActionLogDetail::ParticipantKick(ParticipantTargetDetail {
            target_id: target_id.to_owned(),
            role,
        }),
        Some(actor_id),
        from_unix_millis(at),
    )
}

/// Action-log entry for a role change (`participant.role`): the acting user,
/// the target id, and the role it was given.
#[must_use]
pub fn participant_role_entry(
    actor_id: &str,
    target_id: &str,
    role: Role,
    at: i64,
) -> ActionLogEntry {
    ActionLogEntry::with_detail(
        ActionLogDetail::ParticipantRole(ParticipantTargetDetail {
            target_id: target_id.to_owned(),
            role,
        }),
        Some(actor_id),
        from_unix_millis(at),
    )
}

/// Build an ownership-transfer log entry carrying old/new ids and reason.
#[must_use]
pub fn transfer_entry_with_reason(
    old_owner_id: &str,
    new_owner_id: &str,
    reason: TransferReason,
    at: i64,
) -> ActionLogEntry {
    ActionLogEntry::with_detail(
        transfer_detail(old_owner_id, new_owner_id, Some(reason)),
        Some(new_owner_id),
        from_unix_millis(at),
    )
}

/// Append an ownership-transfer entry (old/new ids + reason), bounded by
/// the passed-in configured limit. Additive to T05's
/// [`crate::room::ownership::transfer_ownership`]: use this at prune / cleanup /
/// join-missing call sites that move the owner themselves.
pub fn record_ownership_transfer(
    state: &mut RoomState,
    old_owner_id: &str,
    new_owner_id: &str,
    reason: TransferReason,
    at: i64,
    configured_limit: u32,
) {
    append_with_limit(
        state,
        transfer_entry_with_reason(old_owner_id, new_owner_id, reason, at),
        configured_limit,
    );
}
