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
//! - [`ActionLogSnapshotEntry`] + [`action_log_newest_first`]: the
//!   `room:snapshot` `actionLog` view, newest entry first.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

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
    let mut entry = ActionLogEntry::new(action, Some(actor_id), at);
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
        at,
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

#[cfg(test)]
mod tests {
    use super::*;
    use bakawatch_schema::room::create_room_state;
    use bakawatch_schema::room::{
        ActionLogSnapshotEntry, action_log_newest_first, persisted_newest_first, snapshot_entry,
    };
    use bakawatch_schema::room::{OwnerKind, Participant, Role};

    fn rigged_state() -> RoomState {
        let mut s = create_room_state("room-9", "owner-0", OwnerKind::User, 1000);
        let mut mod_p = Participant::new(Role::Moderator, 10);
        mod_p.username = Some("mod-name".to_owned());
        s.participants.insert("mod-1".to_owned(), mod_p);
        s
    }

    #[test]
    fn bound_enforced_at_configured_limit() {
        let mut s = rigged_state();
        let limit = action_log_limit(500);
        for i in 0..505 {
            append_with_limit(&mut s, ActionLogEntry::new(&format!("e{i}"), None, i), 500);
        }
        assert_eq!(s.action_log.len(), limit);
        assert_eq!(s.action_log.first().expect("first").action, "e5");
        assert_eq!(s.action_log.last().expect("last").action, "e504");
    }

    #[test]
    fn limit_edge_cases_one_and_thousand() {
        assert_eq!(action_log_limit(1), 1);
        assert_eq!(action_log_limit(1000), 1000);
        // Out-of-range inputs clamp to the config range instead of
        // emptying the log or growing it without bound.
        assert_eq!(action_log_limit(0), 1);
        assert_eq!(action_log_limit(9999), 1000);

        let mut s = rigged_state();
        for i in 0..3 {
            append_with_limit(&mut s, ActionLogEntry::new(&format!("e{i}"), None, i), 1);
        }
        assert_eq!(s.action_log.len(), 1);
        assert_eq!(s.action_log[0].action, "e2");
    }

    #[test]
    fn newest_first_ordering() {
        let mut s = rigged_state();
        for i in 0..3 {
            append_with_limit(&mut s, ActionLogEntry::new(&format!("e{i}"), None, i), 500);
        }
        let newest: Vec<&str> = persisted_newest_first(&s)
            .iter()
            .map(|e| e.action.as_str())
            .collect();
        assert_eq!(newest, vec!["e2", "e1", "e0"]);

        let snap = action_log_newest_first(&s);
        let actions: Vec<&str> = snap.iter().map(|e| e.action.as_str()).collect();
        assert_eq!(actions, vec!["e2", "e1", "e0"]);
        assert!(snap.iter().all(|e| e.room_id == "room-9"));
    }

    #[test]
    fn transfer_entry_carries_old_new_and_reason() {
        for reason in [
            TransferReason::Prune,
            TransferReason::Cleanup,
            TransferReason::JoinMissing,
        ] {
            let mut s = rigged_state();
            record_ownership_transfer(&mut s, "owner-0", "mod-1", reason, 2000, 500);
            let entry = s.action_log.last().expect("transfer entry");
            assert_eq!(entry.action, OWNERSHIP_TRANSFERRED_ACTION);
            let detail = entry.detail.as_ref().expect("detail");
            assert_eq!(detail["previousOwnerId"], json!("owner-0"));
            assert_eq!(detail["newOwnerId"], json!("mod-1"));
            assert_eq!(detail["reason"], json!(reason.as_str()));

            // Snapshot projection keeps ids, reason, actor, and username.
            let snap = action_log_newest_first(&s);
            assert_eq!(snap.len(), 1);
            assert_eq!(snap[0].actor_user_id.as_deref(), Some("mod-1"));
            assert_eq!(snap[0].actor_username.as_deref(), Some("mod-name"));
            assert_eq!(snap[0].payload["reason"], json!(reason.as_str()));
            assert_eq!(snap[0].payload["previousOwnerId"], json!("owner-0"));
            assert_eq!(snap[0].payload["newOwnerId"], json!("mod-1"));
        }
    }

    #[test]
    fn snapshot_error_lifts_only_string_errors() {
        let mut s = rigged_state();
        // String error lifts out; the payload keeps the full object.
        s.action_log.push(ActionLogEntry {
            action: "e-str".to_owned(),
            actor_id: None,
            at: 1,
            detail: Some(json!({"error": "boom", "code": 7})),
        });
        let snap = snapshot_entry(&s, s.action_log.last().expect("entry"));
        assert_eq!(snap.error.as_deref(), Some("boom"));
        assert_eq!(snap.payload["error"], json!("boom"));
        assert_eq!(snap.payload["code"], json!(7));
    }

    #[test]
    fn snapshot_error_malformed_is_none() {
        let mut s = rigged_state();
        // Non-string errors degrade to None (previous `as_str` behaviour).
        for (name, detail) in [
            ("number", json!({"error": 42})),
            ("object", json!({"error": {"code": 1}})),
            ("array", json!({"error": ["boom"]})),
            ("bool", json!({"error": true})),
            ("null", json!({"error": null})),
            ("missing", json!({"code": 7})),
        ] {
            s.action_log.push(ActionLogEntry {
                action: format!("e-{name}"),
                actor_id: None,
                at: 1,
                detail: Some(detail),
            });
            let snap = snapshot_entry(&s, s.action_log.last().expect("entry"));
            assert_eq!(snap.error, None, "malformed error {name} must be None");
            s.action_log.pop();
        }
        // Non-object details never carry an error.
        for (name, detail) in [
            ("string", Value::String("boom".to_owned())),
            ("number", json!(42)),
            ("array", json!(["boom"])),
        ] {
            s.action_log.push(ActionLogEntry {
                action: format!("e-{name}"),
                actor_id: None,
                at: 1,
                detail: Some(detail),
            });
            let snap = snapshot_entry(&s, s.action_log.last().expect("entry"));
            assert_eq!(snap.error, None, "non-object detail {name} has no error");
            s.action_log.pop();
        }
    }
    #[test]
    fn snapshot_json_round_trip_is_camel_case() {
        let mut s = rigged_state();
        record_ownership_transfer(&mut s, "owner-0", "mod-1", TransferReason::Prune, 2000, 500);
        let snap = action_log_newest_first(&s);
        let json = serde_json::to_string(&snap).expect("serialize snapshot log");
        for name in [
            "roomId",
            "actorUserId",
            "actorUsername",
            "action",
            "payload",
            "at",
        ] {
            assert!(json.contains(&format!("\"{name}\"")), "missing {name}");
        }
        assert!(!json.contains("room_id"), "snake_case leaked");
        assert!(!json.contains("actor_user_id"), "snake_case leaked");
        let back: Vec<ActionLogSnapshotEntry> =
            serde_json::from_str(&json).expect("deserialize snapshot log");
        assert_eq!(back, snap);

        // Optional fields omit cleanly: anonymous entry has no actor/error.
        let anon = ActionLogSnapshotEntry {
            at: 1,
            room_id: "r".to_owned(),
            actor_user_id: None,
            actor_username: None,
            action: "e".to_owned(),
            payload: json!({}),
            error: None,
        };
        let anon_json = serde_json::to_string(&anon).expect("serialize");
        assert!(!anon_json.contains("actorUserId"));
        assert!(!anon_json.contains("actorUsername"));
        assert!(!anon_json.contains("error"));
        let anon_back: ActionLogSnapshotEntry =
            serde_json::from_str(&anon_json).expect("deserialize");
        assert_eq!(anon_back, anon);
    }
}
