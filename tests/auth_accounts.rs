//! Account claim tests over the in-process [`KevyStore`].
//!
//! Moved out of the `bakasync-api` crate (SYNC-208 step 7): the fake lives
//! in the monolith test support, so the script-behaviour tests run here
//! against the real `KevyStore` instead of a second fake.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented
)]
// Test-only crate: tests fail loudly on bugs instead of threading typed
// errors everywhere (see `Cargo.toml [lints]`).

mod support;

use support::kevy_store::KevyStore;

use bakasync_api::auth::accounts::SITE_ROLE_USER;
use bakasync_api::auth::accounts::{
    RegisterOutcome, find_account_by_name, new_uid, register_account,
};

#[tokio::test]
async fn register_claims_name_once_case_insensitive() {
    let store = KevyStore::default();
    let first = register_account(&store, "Alice", "hash-1").await.unwrap();
    let uid = match first {
        RegisterOutcome::Created { uid } => uid,
        RegisterOutcome::NameTaken => panic!("first claim must succeed"),
    };
    assert!(!uid.is_empty());

    // Exact duplicate and case variations are all rejected.
    for dup in ["Alice", "ALICE", "alice", "aLiCe"] {
        assert_eq!(
            register_account(&store, dup, "hash-2").await.unwrap(),
            RegisterOutcome::NameTaken,
            "duplicate: {dup}"
        );
    }

    // The winner's row reads back; the username keeps its case.
    let found = find_account_by_name(&store, "aLiCe")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(found.uid, uid);
    assert_eq!(found.username, "Alice");
    assert_eq!(found.site_role, SITE_ROLE_USER);
    assert!(!found.disabled);
}

#[tokio::test]
async fn unknown_name_finds_nothing() {
    let store = KevyStore::default();
    assert_eq!(find_account_by_name(&store, "nobody").await.unwrap(), None);
}

#[test]
fn uid_is_22_char_base64url() {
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
