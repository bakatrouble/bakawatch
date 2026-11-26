//! Account claim tests against the live store.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented,
    reason = "test code: panics and dbg output are the failure report"
)]
// Test-only crate: tests fail loudly on bugs instead of threading typed
// errors everywhere (see `Cargo.toml [lints]`).

use bakawatch_schema::room::SiteRole;
use bakawatch_store::accounts::{RegisterOutcome, new_uid};
use bakawatch_store::test_helpers::live_store;

#[tokio::test]
async fn register_claims_name_once_case_insensitive() {
    let store = live_store().await;
    let first = store
        .accounts
        .create_account("Alice", "hash-1")
        .await
        .unwrap();
    let uid = match first {
        RegisterOutcome::Created { uid } => uid,
        RegisterOutcome::NameTaken => panic!("first claim must succeed"),
    };
    assert_ne!(uid, "");

    // Exact duplicate and case variations are all rejected.
    for dup in ["Alice", "ALICE", "alice", "aLiCe"] {
        assert_eq!(
            store.accounts.create_account(dup, "hash-2").await.unwrap(),
            RegisterOutcome::NameTaken,
            "duplicate: {dup}"
        );
    }

    // The winner's row reads back; the username keeps its case.
    let found = store
        .accounts
        .find_by_username("aLiCe")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(found.uid, uid);
    assert_eq!(found.username, "Alice");
    assert_eq!(found.site_role, SiteRole::User.as_str());
    assert!(!found.disabled);
}

#[tokio::test]
async fn unknown_name_finds_nothing() {
    let store = live_store().await;
    assert_eq!(
        store.accounts.find_by_username("nobody").await.unwrap(),
        None
    );
}

#[tokio::test]
async fn uid_is_22_char_base64url() {
    for _ in 0..16 {
        let uid = new_uid();
        assert_eq!(uid.len(), 22);
        assert!(
            uid.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        );
    }
    assert_ne!(new_uid(), new_uid());
}
