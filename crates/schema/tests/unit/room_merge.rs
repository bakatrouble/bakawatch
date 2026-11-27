use std::collections::HashMap;

use bakawatch_schema::instant::from_unix_millis;
use bakawatch_schema::room::{
    EphemeralRoom, OwnerKind, Participant, Role, RoomState, SplitRoom, create_room_state,
};

/// A room with a moderator and a guest, both joined, then split into halves.
fn split_with_two_joined() -> SplitRoom {
    let mut state = create_room_state("r", "owner", OwnerKind::User, 1);
    state.add_participant(
        "mod",
        Participant::new(Role::Moderator, from_unix_millis(2)),
        2,
    );
    state.add_participant(
        "guest",
        Participant::new(Role::Guest, from_unix_millis(3)),
        3,
    );
    SplitRoom::from(&state)
}

#[test]
fn presence_less_guest_is_not_a_participant() {
    let split = split_with_two_joined();
    let mut ephemeral: EphemeralRoom = split.ephemeral;
    // Both lose their live presence, as after a departure that left the row.
    ephemeral.participants.remove("mod");
    ephemeral.participants.remove("guest");

    let merged = RoomState::merge(split.durable, ephemeral, &HashMap::new());

    assert!(!merged.participants.contains_key("guest"));
    assert_eq!(merged.participants["mod"].role, Role::Moderator);
}

#[test]
fn unheartbeated_before_picks_only_old_rows_that_never_heartbeated() {
    let mut state = create_room_state("r", "owner", OwnerKind::User, 1);
    state.add_participant(
        "old-silent",
        Participant::new(Role::Guest, from_unix_millis(10)),
        10,
    );
    state.add_participant(
        "new-silent",
        Participant::new(Role::Guest, from_unix_millis(900)),
        900,
    );
    state.add_participant(
        "old-beating",
        Participant::new(Role::Guest, from_unix_millis(10)),
        10,
    );
    state
        .participants
        .get_mut("old-beating")
        .expect("present")
        .presence
        .updated_at = 500;

    let picked = state.unheartbeated_before(100);

    assert_eq!(picked, vec!["old-silent".to_owned()]);
}

#[test]
fn live_guest_keeps_its_participant_row() {
    let split = split_with_two_joined();
    let merged = RoomState::merge(split.durable, split.ephemeral, &HashMap::new());

    assert!(merged.participants.contains_key("guest"));
    assert_eq!(merged.participants["guest"].role, Role::Guest);
}
