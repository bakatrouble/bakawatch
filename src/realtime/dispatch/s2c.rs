//! S2C events beyond the join triple (`PLAN.md` §2.3, T09 follow-up).
//!
//! [`super::join`] builds `room:snapshot`, `session:capabilities`, and
//! `room:control` for the join flow itself. This module adds the constructors
//! the follow-up wiring needs: the `room:state` legacy alias, the
//! `room:admission:changed` notice, the `session:capabilities` variant with
//! an optional `viewerToken`, and `room:deleted`. Emission timing stays with
//! the callers: admission changes and deletion are owned by their own
//! tickets; the transport only forwards what it is given (and closes the
//! socket on `room:deleted`).

use serde_json::Value;

use super::super::state::{Role, RoomState};
use crate::ws::schema::s2c::{PresenceEntry, RoomStateMessage, snapshot_payload};
use crate::ws::schema::s2c_notices::{
    AdmissionChangedMessage, AdmissionChangedPayload, RoomDeletedMessage, RoomDeletedPayload,
    SessionCapabilitiesMessage, SessionCapabilitiesPayload,
};

/// `room:state`: legacy alias of the snapshot with the same payload.
/// Kept because the old client accepted both names; new code emits the
/// `room:snapshot` form and this alias only where a legacy surface needs it.
#[must_use]
pub fn state_event(state: &RoomState, youtube_iframe_default: bool) -> Value {
    let message = RoomStateMessage {
        msg_type: "room:state".to_owned(),
        room_id: state.room_id.clone(),
        payload: snapshot_payload(state, youtube_iframe_default),
    };
    serde_json::to_value(message).unwrap_or(Value::Null)
}

/// `room:admission:changed`: emitted when the join password or the default
/// role changes. Carries the public admission view only — never the
/// password hash or salt.
#[must_use]
pub fn admission_changed_event(state: &RoomState) -> Value {
    let security = &state.room_security;
    let message = AdmissionChangedMessage {
        msg_type: "room:admission:changed".to_owned(),
        room_id: state.room_id.clone(),
        payload: AdmissionChangedPayload {
            room_id: state.room_id.clone(),
            admission_version: security.admission_version,
            join_password_enabled: security.join_password_enabled,
            join_password_updated_at: security.join_password_updated_at,
            default_join_role: security.default_join_role,
            structural_revision: state.structural_revision,
        },
    };
    serde_json::to_value(message).unwrap_or(Value::Null)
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
    let message = SessionCapabilitiesMessage {
        msg_type: "session:capabilities".to_owned(),
        room_id: room_id.to_owned(),
        payload: SessionCapabilitiesPayload {
            room_id: room_id.to_owned(),
            user_id: user_id.to_owned(),
            role,
            can_mutate: !matches!(role, Role::Guest),
            viewer_token: viewer_token.map(str::to_owned),
        },
    };
    serde_json::to_value(message).unwrap_or(Value::Null)
}

/// `room:deleted`: the room is gone (T25 owns the deletion itself). Sockets
/// in the room display this and then the server closes them — the transport
/// treats this event as a close signal for member sockets.
#[must_use]
pub fn room_deleted_event(room_id: &str) -> Value {
    let message = RoomDeletedMessage {
        msg_type: "room:deleted".to_owned(),
        room_id: room_id.to_owned(),
        payload: RoomDeletedPayload {
            room_id: room_id.to_owned(),
        },
    };
    serde_json::to_value(message).unwrap_or(Value::Null)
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
    use super::super::super::room_security::set_join_password;
    use super::super::super::state::{OwnerKind, create_room_state};
    use super::*;

    fn sample_state() -> RoomState {
        create_room_state("room-1", "owner-1", OwnerKind::User, 100)
    }

    #[test]
    fn state_alias_matches_snapshot_payload() {
        let state = sample_state();
        let alias = state_event(&state, false);
        let snapshot = super::super::snapshot::build_snapshot_value(&state, false);
        assert_eq!(alias["type"], "room:state");
        assert_eq!(alias["payload"], snapshot["payload"]);
        assert_eq!(alias["roomId"], "room-1");
    }

    #[test]
    fn admission_changed_carries_public_view_only() {
        let mut state = sample_state();
        set_join_password(&mut state, "s3cret-password", 200).expect("set password");
        let event = admission_changed_event(&state);
        assert_eq!(event["type"], "room:admission:changed");
        assert_eq!(event["payload"]["admissionVersion"], 2);
        assert_eq!(event["payload"]["joinPasswordEnabled"], true);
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
        use super::super::super::state::{Participant, add_participant};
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
        use super::super::super::state::{Participant, add_participant};
        let mut state = sample_state();
        add_participant(&mut state, "u1", Participant::new(Role::Guest, 10), 10);
        let entries = presence_entries(&state);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].user_id, "u1");
        assert_eq!(entries[0].role, "guest");
    }
}
