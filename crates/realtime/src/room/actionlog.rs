//! Action-log helpers (ticket T13).
//!
//! [`bakawatch_schema::room::ActionLogEntry`] and [`crate::room::state::append_action_log`]
//! (from T05) are the persisted shape and stay untouched. This module adds:
//! - [`action_log_limit`]: converts the configured `ROOM_ACTION_LOG_LIMIT`
//!   value (passed in, never re-read from env) to the `usize` the append
//!   helpers take, clamped to the config range `1..=1000`.
//! - [`TransferReason`]: why ownership moved (`prune`, `cleanup`,
//!   `join-missing`).
//! - [`transfer_entry_with_reason`] / [`record_ownership_transfer`]:
//!   constructors that include old owner id, new owner id, and reason.
//! - the `room:snapshot` `actionLog` view: [`crate::dispatch::snapshot`]
//!   builds it with [`bakawatch_schema::room::action_log_newest_first`]
//!   (newest entry first).

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use bakawatch_schema::instant::from_unix_millis;

use crate::room::ownership::OWNERSHIP_TRANSFERRED_ACTION;
use crate::room::state::append_action_log;
use bakawatch_schema::room::{ActionLogEntry, Role, RoomState};

/// Why ownership transferred. Serialized kebab-case (`join-missing`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TransferReason {
    Prune,
    Cleanup,
    JoinMissing,
}

impl TransferReason {
    /// Wire string for this reason.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Prune => "prune",
            Self::Cleanup => "cleanup",
            Self::JoinMissing => "join-missing",
        }
    }
}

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

/// Detail/payload object for an ownership transfer: old id, new id, reason.
///
/// Keys `previousOwnerId` / `newOwnerId` match the T05 entry for cross-version
/// agreement; `reason` is the T13 addition.
#[must_use]
pub fn transfer_payload(old_owner_id: &str, new_owner_id: &str, reason: TransferReason) -> Value {
    json!({
        "previousOwnerId": old_owner_id,
        "newOwnerId": new_owner_id,
        "reason": reason.as_str(),
    })
}

/// Action-log entry for a moderation change (`participant.role` or
/// `participant.kick`): the acting user, and the target id with the role
/// it holds in the entry's `role` (the new role for a role change, the
/// removed role for a kick).
#[must_use]
pub fn participant_action_entry(
    action: &str,
    actor_id: &str,
    target_id: &str,
    role: Role,
    at: i64,
) -> ActionLogEntry {
    let mut entry = ActionLogEntry::new(action, Some(actor_id), from_unix_millis(at));
    entry.detail = Some(json!({ "targetId": target_id, "role": role }));
    entry
}

/// Build an ownership-transfer log entry carrying old/new ids and reason.
#[must_use]
pub fn transfer_entry_with_reason(
    old_owner_id: &str,
    new_owner_id: &str,
    reason: TransferReason,
    at: i64,
) -> ActionLogEntry {
    ActionLogEntry {
        action: OWNERSHIP_TRANSFERRED_ACTION.to_owned(),
        actor_id: Some(new_owner_id.to_owned()),
        at: from_unix_millis(at),
        detail: Some(transfer_payload(old_owner_id, new_owner_id, reason)),
    }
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
