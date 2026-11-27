use bakawatch_schema::instant::from_unix_millis;
use bakawatch_schema::room::action_detail::{ActionLogDetail, ParticipantTargetDetail};
use bakawatch_schema::room::{OwnerKind, Participant, Role, RoomState, create_room_state};

/// The creator `owner` (joined at 10), a moderator who joined at 20 and one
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
        Participant::new(Role::Moderator, from_unix_millis(30)),
        1002,
    );
    s.add_participant(
        "early-mod",
        Participant::new(Role::Moderator, from_unix_millis(20)),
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

#[test]
fn promotion_is_skipped_while_a_connected_owner_remains() {
    let mut s = rigged_state();
    assert_eq!(s.promote_successor(3000, 500), None);
    assert_eq!(s.owner_ids(), ["owner"]);
}

#[test]
fn successor_is_the_oldest_connected_moderator_before_any_guest() {
    let mut s = rigged_state();
    s.remove_participant("owner", 3000);
    assert_eq!(s.successor_candidate().as_deref(), Some("early-mod"));

    let next = s.promote_successor(3000, 500);
    assert_eq!(next.as_deref(), Some("early-mod"));
    assert_eq!(s.owner_ids(), ["early-mod", "owner"]);
    assert!(s.has_connected_owner());
    assert_eq!(s.updated_at, from_unix_millis(3000));
}

#[test]
fn promotion_logs_a_participant_role_entry_with_no_actor() {
    let mut s = rigged_state();
    s.remove_participant("owner", 3000);
    s.promote_successor(3000, 500);
    let entry = s.action_log.last().expect("entry");
    assert_eq!(entry.actor_id, None);
    assert_eq!(
        entry.detail,
        Some(ActionLogDetail::ParticipantRole(ParticipantTargetDetail {
            target_id: "early-mod".to_owned(),
            role: Role::Owner,
        }))
    );
}

#[test]
fn successor_falls_back_to_the_oldest_connected_guest() {
    let mut s = rigged_state();
    s.remove_participant("owner", 3000);
    s.remove_participant("early-mod", 3001);
    s.remove_participant("late-mod", 3002);
    assert_eq!(
        s.promote_successor(3003, 500).as_deref(),
        Some("early-guest")
    );
}

#[test]
fn no_successor_when_nobody_is_connected() {
    let mut s = rigged_state();
    s.remove_participant("owner", 3000);
    s.remove_participant("early-guest", 3001);
    s.remove_participant("early-mod", 3002);
    s.remove_participant("late-mod", 3003);
    assert_eq!(s.promote_successor(3004, 500), None);
    assert_eq!(s.owner_ids(), ["owner"]);
}
