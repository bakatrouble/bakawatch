//! `room:snapshot` projection (`PLAN.md` §2.3, T09).
//!
//! The snapshot serializes the room state through a public projection: the
//! room-security block goes through
//! [`crate::realtime::room_security::public_projection`] so
//! `joinPasswordHash` / `joinPasswordSalt` never leave the server, and the
//! action log uses the T13 newest-first helper
//! ([`crate::realtime::actionlog::action_log_newest_first`]).

use serde_json::{Value, json};

use super::super::{actionlog, room_security, state::RoomState};

/// Build the `room:snapshot` S2C envelope for `state`.
///
/// Shape: `{type: "room:snapshot", roomId, payload: {...}}`. The payload
/// carries the public security view (no hash/salt) and the action log
/// newest-first. Unknown future state fields ride along via the normal
/// struct serialization of the whitelisted fields below.
#[must_use]
pub fn build_snapshot_value(state: &RoomState) -> Value {
    json!({
        "type": "room:snapshot",
        "roomId": state.room_id,
        "payload": {
            "roomId": state.room_id,
            "ownerId": state.owner_id,
            "playlist": state.playlist,
            "currentIndex": state.current_index,
            "playback": state.playback,
            "participants": state.participants,
            "actionLog": actionlog::action_log_newest_first(state),
            "roomSecurity": room_security::public_projection(state),
            "updatedAt": state.updated_at,
            "generation": state.generation,
            "structuralRevision": state.structural_revision,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::super::super::state::{ActionLogEntry, OwnerKind, create_room_state};
    use super::*;

    #[test]
    fn snapshot_never_contains_password_hash_or_salt() {
        let mut s = create_room_state("room-1", "owner-1", OwnerKind::User, 100);
        super::super::super::room_security::set_join_password(&mut s, "s3cret-password", 101)
            .expect("set password");
        let text = serde_json::to_string(&build_snapshot_value(&s)).expect("serialize");
        for leaked in ["joinPasswordHash", "joinPasswordSalt"] {
            assert!(!text.contains(leaked), "secret leaked: {leaked}");
        }
        assert!(text.contains("joinPasswordEnabled"));
        assert!(text.contains("\"type\":\"room:snapshot\""));
    }

    #[test]
    fn snapshot_action_log_is_newest_first() {
        let mut s = create_room_state("room-1", "owner-1", OwnerKind::User, 100);
        for i in 0..3 {
            super::super::super::state::append_action_log(
                &mut s,
                ActionLogEntry::new(&format!("e{i}"), None, i),
                500,
            );
        }
        let snap = build_snapshot_value(&s);
        let actions: Vec<&str> = snap["payload"]["actionLog"]
            .as_array()
            .expect("actionLog array")
            .iter()
            .map(|e| e["action"].as_str().expect("action str"))
            .collect();
        assert_eq!(actions, vec!["e2", "e1", "e0"]);
    }
}
