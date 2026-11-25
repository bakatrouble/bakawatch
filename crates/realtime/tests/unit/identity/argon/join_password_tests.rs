use bakawatch_realtime::identity::argon::*;
use bakawatch_realtime::room::security::RoomSecurityError;
use bakawatch_schema::room::OwnerKind;
use bakawatch_schema::room::RoomState;
use bakawatch_schema::room::create_room_state;

fn room() -> RoomState {
    create_room_state("room-1", "owner-1", OwnerKind::User, 1_700_000_000_000)
}

#[test]
fn set_then_verify_true() {
    let mut s = room();
    set_join_password(&mut s, "correct horse battery staple", 100).expect("set");
    assert!(s.room_security.join_password_enabled);
    assert!(verify_join_password(&s, "correct horse battery staple"));
}

#[test]
fn wrong_password_does_not_verify() {
    let mut s = room();
    set_join_password(&mut s, "correct horse battery staple", 100).expect("set");
    assert!(!verify_join_password(&s, "wrong password"));
    assert!(!verify_join_password(&s, ""));
}

#[test]
fn set_rejects_empty_password() {
    let mut s = room();
    assert_eq!(
        set_join_password(&mut s, "", 100),
        Err(RoomSecurityError::EmptyPassword)
    );
    assert!(!s.room_security.join_password_enabled);
}

#[test]
fn no_password_verifies_nothing() {
    assert!(!verify_join_password(&room(), "anything"));
}
