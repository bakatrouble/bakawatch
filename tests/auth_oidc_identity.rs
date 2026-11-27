//! OIDC identity-row tests against the live store.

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

use bakawatch_store::repos::identities::{ClaimOidcOutcome, NewOidcAccount};
use bakawatch_store::test_helpers::live_store;

#[tokio::test]
async fn lookup_miss_then_claim_then_hit() {
    let store = live_store().await;
    assert_eq!(
        store
            .identities
            .lookup_identity("oidc", "sub-1")
            .await
            .unwrap(),
        None
    );
    let outcome = store
        .identities
        .claim_oidc_account(NewOidcAccount {
            provider: "oidc",
            subject: "sub-1",
            uid: "u1",
            username: "Alice",
            created_at: time::OffsetDateTime::UNIX_EPOCH,
        })
        .await
        .unwrap();
    assert_eq!(outcome, ClaimOidcOutcome::Created);
    assert_eq!(
        store
            .identities
            .lookup_identity("oidc", "sub-1")
            .await
            .unwrap(),
        Some("u1".to_owned())
    );
    // The OIDC-only row has no password and advertises the OIDC method.
    let row = store.accounts.find_by_uid("u1").await.unwrap().unwrap();
    assert_eq!(row.username, "Alice");
    assert!(!row.has_password);
    assert_eq!(
        store.identities.load_identities("u1").await.unwrap(),
        ["oidc"]
    );
}

#[tokio::test]
async fn name_taken_identity_taken_and_uid_collision() {
    fn mk<'a>(username: &'a str, subject: &'a str, uid: &'a str) -> NewOidcAccount<'a> {
        NewOidcAccount {
            provider: "oidc",
            subject,
            uid,
            username,
            created_at: time::OffsetDateTime::UNIX_EPOCH,
        }
    }
    let store = live_store().await;
    assert_eq!(
        store
            .identities
            .claim_oidc_account(mk("Bob", "s1", "u1"))
            .await
            .unwrap(),
        ClaimOidcOutcome::Created
    );
    // Same name, fresh uid and identity: name wins.
    assert_eq!(
        store
            .identities
            .claim_oidc_account(mk("Bob", "s2", "u2"))
            .await
            .unwrap(),
        ClaimOidcOutcome::NameTaken
    );
    // Same identity, fresh name and uid: link wins (concurrent login).
    assert_eq!(
        store
            .identities
            .claim_oidc_account(mk("Bob2", "s1", "u3"))
            .await
            .unwrap(),
        ClaimOidcOutcome::IdentityTaken
    );
    // Same uid, fresh name and identity: uid collision, retry.
    assert_eq!(
        store
            .identities
            .claim_oidc_account(mk("Bob3", "s3", "u1"))
            .await
            .unwrap(),
        ClaimOidcOutcome::UidCollision
    );
    // Load of an unknown uid's identities is empty, not an error.
    assert_eq!(
        store.identities.load_identities("nope").await.unwrap(),
        [] as [std::string::String; 0]
    );
}
