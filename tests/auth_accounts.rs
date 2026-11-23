//! Account claim tests over the in-process [`SqlStore`],
//! against the real store instead of a second fake.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented
)]
// Test-only crate: tests fail loudly on bugs instead of threading typed
// errors everywhere (see `Cargo.toml [lints]`).

use bakawatch_store::accounts::SITE_ROLE_USER;
use bakawatch_store::accounts::{RegisterOutcome, find_account_by_name, new_uid, register_account};
use bakawatch_store::test_helpers::{live_sql, live_valkey};

#[tokio::test]
async fn register_claims_name_once_case_insensitive() {
    let valkey = live_valkey().await;
    let store = live_sql(&valkey.store).await;
    let first = register_account(&store, "Alice", "hash-1").await.unwrap();
    let uid = match first {
        RegisterOutcome::Created { uid } => uid,
        RegisterOutcome::NameTaken => panic!("first claim must succeed"),
    };
    assert_ne!(uid, "");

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
    let valkey = live_valkey().await;
    let store = live_sql(&valkey.store).await;
    assert_eq!(find_account_by_name(&store, "nobody").await.unwrap(), None);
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
