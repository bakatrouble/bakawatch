//! OIDC login-flow helper tests over the in-process [`SqlStore`],
//! against the real store instead of a second fake.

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

use tower_sessions::MemoryStore;

use bakawatch_auth::oidc::flow::{PendingLogin, save_pending, take_pending};
use bakawatch_auth::session::test_session;
use bakawatch_store::repos::identities::{
    FindOrCreateOutcome, derive_username, find_or_create_account, suffixed,
};
use bakawatch_store::test_helpers::{live_sql, live_valkey};

#[tokio::test]
async fn username_prefers_preferred_username() {
    assert_eq!(derive_username(Some("Alice_99"), "sub"), "Alice_99");
    // Invalid chars are stripped, not rejected.
    assert_eq!(derive_username(Some("a b@c!"), "sub"), "abc");
    // Too short after sanitize: falls back to the sub.
    assert_eq!(derive_username(Some("a!"), "sub-123"), "oidc-sub-123");
    assert_eq!(derive_username(None, "sub-123"), "oidc-sub-123");
    // Empty sub: constant fallback (still valid).
    assert_eq!(derive_username(None, ""), "oidc-user");
    assert_eq!(derive_username(Some(""), "!"), "oidc-user");
    // Capped at 32 chars.
    assert_eq!(derive_username(Some(&"a".repeat(40)), "s").len(), 32);
    // Suffixing caps the base so the total stays 32.
    assert_eq!(suffixed(&"a".repeat(32), 2).len(), 32);
    assert!(suffixed(&"a".repeat(32), 2).ends_with("-2"));
    assert_eq!(suffixed("alice", 2), "alice-2");
}

#[tokio::test]
async fn pending_roundtrip_is_one_time() {
    let session = test_session(MemoryStore::default());
    assert_eq!(take_pending(&session).await, None);
    let pending = PendingLogin {
        state: "s".to_owned(),
        nonce: "n".to_owned(),
        pkce_verifier: "v".to_owned(),
    };
    save_pending(&session, &pending).await.unwrap();
    assert_eq!(take_pending(&session).await, Some(pending));
    assert_eq!(take_pending(&session).await, None);
}

#[tokio::test]
async fn find_creates_then_finds_without_email() {
    let valkey = live_valkey().await;
    let store = live_sql(&valkey.store).await;
    let created = find_or_create_account(&store, Some("Alice"), "sub-1")
        .await
        .unwrap();
    let uid = match created {
        FindOrCreateOutcome::Created { account } => {
            assert_eq!(account.username, "Alice");
            assert!(!account.has_password);
            account.uid
        }
        FindOrCreateOutcome::Found { .. } => panic!("first login must create"),
    };
    // Same sub, different username hint: the link wins, no new account,
    // no email merge involved.
    let found = find_or_create_account(&store, Some("SomeoneElse"), "sub-1")
        .await
        .unwrap();
    match found {
        FindOrCreateOutcome::Found { account } => {
            assert_eq!(account.uid, uid);
            assert_eq!(account.username, "Alice");
        }
        FindOrCreateOutcome::Created { .. } => panic!("linked login must find"),
    }
}

#[tokio::test]
async fn find_or_create_suffixes_taken_names() {
    let valkey = live_valkey().await;
    let store = live_sql(&valkey.store).await;
    let first = find_or_create_account(&store, Some("Bob"), "sub-1")
        .await
        .unwrap();
    let second = find_or_create_account(&store, Some("Bob"), "sub-2")
        .await
        .unwrap();
    let (FindOrCreateOutcome::Created { account: a }, FindOrCreateOutcome::Created { account: b }) =
        (first, second)
    else {
        panic!("both logins must create")
    };
    assert_eq!(a.username, "Bob");
    assert_eq!(b.username, "Bob-2");
    assert_ne!(a.uid, b.uid);
}
