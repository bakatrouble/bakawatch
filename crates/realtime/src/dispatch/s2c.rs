//! S2C events beyond the join triple.
//!
//! [`super::join`] builds `room:snapshot`, `session:capabilities`, and
//! `room:control` for the join flow itself. This module adds the constructors
//! the follow-up wiring needs: the `room:admission:changed` notice, the
//! `session:capabilities` variant with
//! an optional `viewerToken`, and `room:deleted`. Emission timing stays with
//! the callers: admission changes and deletion are owned by their own
//! tickets; the transport only forwards what it is given (and closes the
//! socket on `room:deleted`).

use serde_json::Value;

use bakasync_schema::room::{Role, RoomState};
use bakasync_schema::shared::PresenceEntry;
use bakasync_schema::shared::{
    AdmissionChangedMessage, RoomDeletedMessage, SessionCapabilitiesMessage,
};

/// `room:admission:changed`: emitted when the join password or the default
/// role changes. Carries the public admission view only — never the
/// password hash or salt.
#[must_use]
pub fn admission_changed_event(state: &RoomState) -> Value {
    serde_json::to_value(AdmissionChangedMessage::of(state)).unwrap_or(Value::Null)
}

/// `session:capabilities` with an optional `viewerToken`. The token is
/// minted by the local-file gate (a later ticket); it is omitted when
/// `None`, which matches the join flow's [`super::join::capabilities_event`].
#[must_use]
pub fn capabilities_event_full(
    room_id: &str,
    user_id: &str,
    role: Role,
    viewer_token: Option<&str>,
) -> Value {
    serde_json::to_value(SessionCapabilitiesMessage::new(
        room_id,
        user_id,
        role,
        viewer_token,
    ))
    .unwrap_or(Value::Null)
}

/// `room:deleted`: the room is gone (T25 owns the deletion itself). Sockets
/// in the room display this and then the server closes them — the transport
/// treats this event as a close signal for member sockets.
#[must_use]
pub fn room_deleted_event(room_id: &str) -> Value {
    serde_json::to_value(RoomDeletedMessage::new(room_id)).unwrap_or(Value::Null)
}

/// Presence entries for `presence:batch`: one per participant with the
/// fields the ticker may share (`userId`, `role`, display name, join time).
/// Per-user clocks (`paused`, `loading`, `error`, `currentTimeMs`,
/// `updatedAt`) ride along once `participant:update` lands.
#[must_use]
pub fn presence_entries(state: &RoomState) -> Vec<PresenceEntry> {
    // Join order, then id: iterating the participant map alone reorders the
    // list between batches, which made the viewers strip jump around.
    let mut ids: Vec<&String> = state.participants.keys().collect();
    ids.sort_by_key(|id| {
        (
            state.participants.get(*id).map_or(0, |p| p.connected_at),
            id.as_str(),
        )
    });
    ids.into_iter()
        .filter_map(|user_id| super::super::presence::presence_entry(user_id, state))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::argon::set_join_password;
    use bakasync_schema::room::OwnerKind;
    use bakasync_schema::room::create_room_state;

    fn sample_state() -> RoomState {
        create_room_state("room-1", "owner-1", OwnerKind::User, 100)
    }

    #[test]
    fn admission_changed_carries_public_view_only() {
        let mut state = sample_state();
        set_join_password(&mut state, "s3cret-password", 200).expect("set password");
        let event = admission_changed_event(&state);
        assert_eq!(event["type"], "room:admission:changed");
        assert_eq!(event["payload"]["security"]["admissionVersion"], 2);
        assert_eq!(event["payload"]["security"]["joinPasswordEnabled"], true);
        let text = serde_json::to_string(&event).expect("serialize");
        assert!(!text.contains("joinPasswordHash"), "hash leaked");
        assert!(!text.contains("joinPasswordSalt"), "salt leaked");
    }

    #[test]
    fn capabilities_token_optional() {
        let bare = capabilities_event_full("r", "u", Role::Guest, None);
        assert!(bare["payload"].get("viewerToken").is_none());
        assert_eq!(bare["payload"]["canMutate"], false);
        let tokened = capabilities_event_full("r", "u", Role::Owner, Some("vt-1"));
        assert_eq!(tokened["payload"]["viewerToken"], "vt-1");
        assert_eq!(tokened["payload"]["canMutate"], true);
    }

    #[test]
    fn deleted_event_shape() {
        let event = room_deleted_event("room-9");
        assert_eq!(event["type"], "room:deleted");
        assert_eq!(event["roomId"], "room-9");
        assert_eq!(event["payload"]["roomId"], "room-9");
    }

    #[test]
    fn presence_entries_keep_join_order() {
        use bakasync_domain::state::add_participant;
        use bakasync_schema::room::Participant;
        let mut state = sample_state();
        add_participant(&mut state, "u-late", Participant::new(Role::Guest, 30), 30);
        add_participant(&mut state, "u-early", Participant::new(Role::Guest, 10), 10);
        add_participant(&mut state, "u-mid", Participant::new(Role::Guest, 20), 20);
        let entries = presence_entries(&state);
        let ids: Vec<String> = entries.iter().map(|e| e.user_id.clone()).collect();
        assert_eq!(ids, ["u-early", "u-mid", "u-late"]);
    }

    #[test]
    fn presence_entries_list_participants() {
        use bakasync_domain::state::add_participant;
        use bakasync_schema::room::Participant;
        let mut state = sample_state();
        add_participant(&mut state, "u1", Participant::new(Role::Guest, 10), 10);
        let entries = presence_entries(&state);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].user_id, "u1");
        assert_eq!(entries[0].role, Role::Guest);
    }
}
