//! Store-level link bookkeeping: the one-time pending marker, link/unlink
//! outcomes (conflict, already linked, no link), and caller isolation.

use tower_sessions::MemoryStore;

use bakawatch_auth::oidc::link::{save_link_for, take_link_for};
use bakawatch_auth::session::test_session;
use bakawatch_store::Store;
use bakawatch_store::repos::accounts::RegisterOutcome;
use bakawatch_store::repos::identities::{LinkOutcome, UnlinkOutcome};
use bakawatch_store::test_helpers::live_store;

/// A real account (the identity table references accounts), returning its uid.
async fn account(store: &Store, username: &str) -> String {
    match store
        .accounts
        .create_account(username, "")
        .await
        .expect("create account")
    {
        RegisterOutcome::Created { uid } => uid,
        RegisterOutcome::NameTaken => panic!("fixture name taken"),
    }
}

#[tokio::test]
async fn link_marker_is_one_time() {
    let session = test_session(MemoryStore::default());
    assert_eq!(take_link_for(&session).await, None);
    save_link_for(&session, "u1").await.unwrap();
    assert_eq!(take_link_for(&session).await.as_deref(), Some("u1"));
    assert_eq!(take_link_for(&session).await, None);
}

#[tokio::test]
async fn store_link_reports_conflict_then_unlink() {
    let store = live_store().await;
    let u1 = account(&store, "Ada").await;
    let u2 = account(&store, "Bo").await;
    assert_eq!(
        store
            .identities
            .link_identity("oidc", "s1", u1.as_str())
            .await
            .unwrap(),
        LinkOutcome::Linked
    );
    assert_eq!(
        store
            .identities
            .link_identity("oidc", "s1", u1.as_str())
            .await
            .unwrap(),
        LinkOutcome::AlreadyLinked
    );
    assert_eq!(
        store
            .identities
            .link_identity("oidc", "s1", u2.as_str())
            .await
            .unwrap(),
        LinkOutcome::Conflict
    );
    assert_eq!(
        store
            .identities
            .unlink_identity("oidc", "u9")
            .await
            .unwrap(),
        UnlinkOutcome::NoLink
    );
    assert_eq!(
        store
            .identities
            .unlink_identity("oidc", u1.as_str())
            .await
            .unwrap(),
        UnlinkOutcome::Removed
    );
    assert_eq!(
        store
            .identities
            .unlink_identity("oidc", u1.as_str())
            .await
            .unwrap(),
        UnlinkOutcome::NoLink
    );
}

#[tokio::test]
async fn unlink_removes_only_the_caller_identity() {
    let store = live_store().await;
    let u1 = account(&store, "Ada").await;
    let u2 = account(&store, "Bo").await;
    assert_eq!(
        store
            .identities
            .link_identity("oidc", "sub-1", u1.as_str())
            .await
            .unwrap(),
        LinkOutcome::Linked
    );
    assert_eq!(
        store
            .identities
            .link_identity("oidc", "sub-2", u2.as_str())
            .await
            .unwrap(),
        LinkOutcome::Linked
    );
    assert_eq!(
        store
            .identities
            .unlink_identity("oidc", u1.as_str())
            .await
            .unwrap(),
        UnlinkOutcome::Removed
    );

    // u1's identity row and reverse-index member are gone.
    assert_eq!(
        store
            .identities
            .lookup_identity("oidc", "sub-1")
            .await
            .unwrap(),
        None
    );
    assert!(
        !store
            .identities
            .load_identities(u1.as_str())
            .await
            .unwrap()
            .contains(&"oidc".to_owned())
    );

    // u2's link is untouched: row, index member, and login method remain.
    assert_eq!(
        store
            .identities
            .lookup_identity("oidc", "sub-2")
            .await
            .unwrap(),
        Some(u2.as_str().to_owned())
    );
    assert!(
        store
            .identities
            .load_identities(u2.as_str())
            .await
            .unwrap()
            .contains(&"oidc".to_owned())
    );
    assert!(
        store
            .identities
            .load_identities(u2.as_str())
            .await
            .unwrap()
            .contains(&"oidc".to_owned())
    );
}
