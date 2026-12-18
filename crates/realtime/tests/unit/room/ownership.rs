use bakawatch_schema::instant::from_unix_millis;
use bakawatch_schema::room::{OwnerKind, Participant, Role, RoomState, create_room_state};

/// The creator `owner` (joined at 10), a co-host who joined at 20 and one
/// at 30, and a guest who joined at 5.
fn rigged_state() -> RoomState {
    let mut s = create_room_state("r1", "owner", OwnerKind::User, 1000);
    s.add_participant(
        "owner",
        Participant::new(Role::Owner, from_unix_millis(10)),
        1001,
    );
    s.add_participant(
        "late-mod",
        Participant::new(Role::CoHost, from_unix_millis(30)),
        1002,
    );
    s.add_participant(
        "early-mod",
        Participant::new(Role::CoHost, from_unix_millis(20)),
        1003,
    );
    s.add_participant(
        "early-guest",
        Participant::new(Role::Guest, from_unix_millis(5)),
        1004,
    );
    s
}

#[test]
fn owner_ids_are_every_owner_sorted() {
    let mut s = rigged_state();
    assert_eq!(s.owner_ids(), ["owner"]);
    s.set_participant_role("early-mod", Role::Owner, 2000)
        .expect("promote");
    assert_eq!(s.owner_ids(), ["early-mod", "owner"]);
    assert_eq!(s.owner_count(), 2);
    assert!(s.is_owner("early-mod"));
    assert!(!s.is_owner("late-mod"));
}

#[test]
fn a_departed_owner_keeps_the_role_and_is_not_a_connected_owner() {
    let mut s = rigged_state();
    s.remove_participant("owner", 3000);
    assert_eq!(s.owner_ids(), ["owner"]);
    assert!(!s.has_connected_owner());
}
