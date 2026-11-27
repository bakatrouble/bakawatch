use bakawatch_realtime::identity::argon::*;
use bakawatch_schema::room::OwnerKind;
use bakawatch_schema::room::RoomState;
use bakawatch_schema::room::create_room_state;
use bakawatch_schema::room::rules::security::RoomSecurityError;

fn room() -> RoomState {
    create_room_state("room-1", "owner-1", OwnerKind::User, 1_700_000_000_000)
}

#[tokio::test]
async fn set_then_verify_true() {
    let mut s = room();
    set_join_password_async(&mut s, "correct horse battery staple", 100)
        .await
        .expect("set");
    assert!(s.room_security.join_password_enabled);
    assert_eq!(
        verify_join_password_async(&s, "correct horse battery staple").await,
        Ok(true)
    );
}

#[tokio::test]
async fn wrong_password_does_not_verify() {
    let mut s = room();
    set_join_password_async(&mut s, "correct horse battery staple", 100)
        .await
        .expect("set");
    assert_eq!(
        verify_join_password_async(&s, "wrong password").await,
        Ok(false)
    );
    assert_eq!(verify_join_password_async(&s, "").await, Ok(false));
}

#[tokio::test]
async fn set_rejects_empty_password() {
    let mut s = room();
    assert_eq!(
        set_join_password_async(&mut s, "", 100).await,
        Err(RoomSecurityError::EmptyPassword)
    );
    assert!(!s.room_security.join_password_enabled);
}

#[tokio::test]
async fn no_password_verifies_nothing() {
    assert_eq!(
        verify_join_password_async(&room(), "anything").await,
        Ok(false)
    );
}
