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

use bakawatch_schema::room::{Role, RoomState};
use bakawatch_schema::shared::PresenceEntry;
use bakawatch_schema::shared::{
    AdmissionChangedMessage, RoomDeletedMessage, RoomKickedMessage, RoomRenamedMessage,
    SessionCapabilitiesMessage,
};

// `room:admission:changed`: emitted when the join password or the default
// role changes. Carries the public admission view only — never the
// password hash or salt.
//
/// @channel /api/ws
/// Receive an admission change.
/// Password or default-role updates the join gate.
/// @tag room
/// @receive AdmissionChanged: $AdmissionChangedMessage
/// @openapi message AdmissionChanged
/// name: room:admission:changed
#[must_use]
pub fn admission_changed_event(state: &RoomState) -> Value {
    serde_json::to_value(AdmissionChangedMessage::of(state)).unwrap_or(Value::Null)
}

// `session:capabilities` with an optional `viewerToken`. The token is
// minted by the local-file gate (a later ticket); it is omitted when
// `None`, which matches the join flow's [`super::join::capabilities_event`].
//
/// @channel /api/ws
/// Receive session capabilities.
/// Tells the client what this session may do (viewer token included).
/// @tag session
/// @receive SessionCapabilities: $SessionCapabilitiesMessage
/// @openapi message SessionCapabilities
/// name: session:capabilities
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

// `room:deleted`: the room is gone (T25 owns the deletion itself). Sockets
// in the room display this and then the server closes them — the transport
// treats this event as a close signal for member sockets.
//
/// @channel /api/ws
/// Receive the room-gone notice.
/// The room was deleted; the client leaves the socket.
/// @tag room
/// @receive RoomDeleted: $RoomDeletedMessage
/// @openapi message RoomDeleted
/// name: room:deleted
#[must_use]
pub fn room_deleted_event(room_id: &str) -> Value {
    serde_json::to_value(RoomDeletedMessage::new(room_id)).unwrap_or(Value::Null)
}

// `room:renamed`: the owner moved the room to a new slug. Fanned out on the
// old slug's channel so sockets still joined to the old slug learn the new
// one; the client re-joins `nextRoomId`.
//
/// @channel /api/ws
/// Receive the room move notice.
/// The room moved to a new slug; the client re-joins the next room id.
/// @tag room
/// @receive RoomRenamed: $RoomRenamedMessage
/// @openapi message RoomRenamed
/// name: room:renamed
#[must_use]
pub fn room_renamed_event(old_room_id: &str, next_room_id: &str) -> Value {
    serde_json::to_value(RoomRenamedMessage::new(old_room_id, next_room_id)).unwrap_or(Value::Null)
}

// `room:kicked`: this socket's user was removed from the room by a moderator
// or the owner. Fanned out with a room-target so only the removed user's
// sockets get it; the transport then drops the room from their membership.
//
/// @channel /api/ws
/// Receive the removal notice.
/// The socket left the room; the client shows the notice and leaves the page.
/// @tag room
/// @receive RoomKicked: $RoomKickedMessage
/// @openapi message RoomKicked
/// name: room:kicked
#[must_use]
pub fn room_kicked_event(room_id: &str) -> Value {
    serde_json::to_value(RoomKickedMessage::new(room_id)).unwrap_or(Value::Null)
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
        .filter_map(|user_id| crate::room::presence::presence_entry(user_id, state))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::argon::set_join_password;
    use bakawatch_schema::room::OwnerKind;
    use bakawatch_schema::room::create_room_state;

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
        use crate::room::state::add_participant;
        use bakawatch_schema::room::Participant;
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
        use crate::room::state::add_participant;
        use bakawatch_schema::room::Participant;
        let mut state = sample_state();
        add_participant(&mut state, "u1", Participant::new(Role::Guest, 10), 10);
        let entries = presence_entries(&state);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].user_id, "u1");
        assert_eq!(entries[0].role, Role::Guest);
    }
}
