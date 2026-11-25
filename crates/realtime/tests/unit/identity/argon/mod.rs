mod join_password_tests;

use bakawatch_realtime::identity::IdentityError;
use bakawatch_realtime::identity::argon::*;
use bakawatch_realtime::room::security::RoomSecurityError;
use bakawatch_schema::room::OwnerKind;
use bakawatch_schema::room::create_room_state;

/// A real `JoinError` from a panicking blocking task. (Parking or aborting a
/// blocking thread would never return: the runtime waits for blocking threads.)
async fn real_join_error() -> tokio::task::JoinError {
    tokio::task::spawn_blocking(|| -> () { panic!("join error") })
        .await
        .expect_err("panicked task must fail")
}

#[tokio::test]
async fn blocking_passes_values_and_reports_panic() {
    assert_eq!(blocking(|| 42).await.expect("value"), 42);
    let panicked = blocking(|| -> bool {
        panic!("boom");
    })
    .await;
    let join = panicked.expect_err("panic must surface as JoinError");
    assert!(join.is_panic(), "panic, not cancellation");
    let failed = real_join_error().await;
    assert!(failed.is_panic());
}

#[tokio::test]
async fn join_error_maps_to_domain_errors_never_true() {
    let message = blocking_failed(&real_join_error().await);
    assert!(
        message.contains("blocking task failed"),
        "no secret or hash in: {message}"
    );
    let identity: Result<bool, IdentityError> = Err(identity_join_error(&real_join_error().await));
    assert!(identity.is_err());
    assert_ne!(identity.ok(), Some(true));
    let room: Result<bool, RoomSecurityError> =
        Err(room_security_join_error(&real_join_error().await));
    assert!(room.is_err());
    assert_ne!(room.ok(), Some(true));
}

#[tokio::test]
async fn secret_wrappers_match_sync_hash_and_verify() {
    let secret = bakawatch_realtime::identity::generate_secret();
    let sync_hash = bakawatch_realtime::identity::hash_secret(&secret).unwrap();
    let async_hash = hash_secret_async(&secret).await.expect("hash");
    assert!(async_hash.starts_with("$argon2id$"));
    for hash in [&sync_hash, &async_hash] {
        assert!(bakawatch_realtime::identity::verify_secret(&secret, hash));
        assert!(
            verify_secret_async(&secret, hash).await.expect("verify"),
            "same true as sync"
        );
        assert!(
            !verify_secret_async("wrong-secret", hash)
                .await
                .expect("verify"),
            "same false as sync"
        );
    }
    assert!(
        !verify_secret_async(&secret, "not-a-phc-string")
            .await
            .expect("verify"),
        "malformed hash verifies false"
    );
    assert!(
        !verify_secret_async(&secret, "").await.expect("verify"),
        "empty hash verifies false"
    );
}

#[tokio::test]
async fn join_password_wrappers_match_sync_set_and_verify() {
    let mut state = create_room_state("room-1", "owner-1", OwnerKind::User, 100);
    assert_eq!(
        set_join_password_async(&mut state, "", 200).await,
        Err(RoomSecurityError::EmptyPassword),
        "empty password rejected before hashing"
    );
    set_join_password_async(&mut state, "s3cret-pw", 200)
        .await
        .expect("set");
    assert!(state.room_security.join_password_enabled);
    assert_eq!(
        verify_join_password_async(&state, "s3cret-pw").await,
        Ok(true),
        "same true as sync"
    );
    assert_eq!(
        verify_join_password_async(&state, "wrong").await,
        Ok(false),
        "same false as sync"
    );
    let mut unset = create_room_state("room-2", "owner-1", OwnerKind::User, 100);
    bakawatch_realtime::room::security::clear_join_password(&mut unset, 300);
    assert_eq!(
        verify_join_password_async(&unset, "s3cret-pw").await,
        Ok(false),
        "no password set verifies false"
    );
}
