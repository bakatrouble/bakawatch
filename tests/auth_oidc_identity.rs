//! OIDC identity-row tests over the in-process [`KevyStore`].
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

use bakasync_api::auth::accounts::AccountStore as _;
use bakasync_api::auth::oidc_identity::{ClaimOidcOutcome, NewOidcAccount, OidcStore as _};

#[tokio::test]
async fn lookup_miss_then_claim_then_hit() {
    let store = KevyStore::default();
    assert_eq!(store.lookup_identity("oidc", "sub-1").await.unwrap(), None);
    let outcome = store
        .claim_oidc_account(NewOidcAccount {
            name_key: "user:name:alice",
            user_key: "user:u1",
            identities_key: "user:u1:identities",
            provider: "oidc",
            subject: "sub-1",
            uid: "u1",
            username: "Alice",
            created_at: "0",
        })
        .await
        .unwrap();
    assert_eq!(outcome, ClaimOidcOutcome::Created);
    assert_eq!(
        store.lookup_identity("oidc", "sub-1").await.unwrap(),
        Some("u1".to_owned())
    );
    // The OIDC-only row has no password and advertises the OIDC method.
    let row = store.load_account("u1").await.unwrap().unwrap();
    assert_eq!(row.username, "Alice");
    assert_eq!(row.password_hash, "");
    assert_eq!(store.load_identities("u1").await.unwrap(), ["oidc"]);
}

#[tokio::test]
async fn name_taken_identity_taken_and_uid_collision() {
    fn mk<'a>(
        name_key: &'a str,
        user_key: &'a str,
        identities_key: &'a str,
        subject: &'a str,
        uid: &'a str,
    ) -> NewOidcAccount<'a> {
        NewOidcAccount {
            name_key,
            user_key,
            identities_key,
            provider: "oidc",
            subject,
            uid,
            username: "Bob",
            created_at: "0",
        }
    }
    let store = KevyStore::default();
    assert_eq!(
        store
            .claim_oidc_account(mk(
                "user:name:bob",
                "user:u1",
                "user:u1:identities",
                "s1",
                "u1"
            ))
            .await
            .unwrap(),
        ClaimOidcOutcome::Created
    );
    // Same name, fresh uid and identity: name wins.
    assert_eq!(
        store
            .claim_oidc_account(mk(
                "user:name:bob",
                "user:u2",
                "user:u2:identities",
                "s2",
                "u2"
            ))
            .await
            .unwrap(),
        ClaimOidcOutcome::NameTaken
    );
    // Same identity, fresh name and uid: link wins (concurrent login).
    assert_eq!(
        store
            .claim_oidc_account(mk(
                "user:name:bob2",
                "user:u3",
                "user:u3:identities",
                "s1",
                "u3"
            ))
            .await
            .unwrap(),
        ClaimOidcOutcome::IdentityTaken
    );
    // Same uid, fresh name and identity: uid collision, retry.
    assert_eq!(
        store
            .claim_oidc_account(mk(
                "user:name:bob3",
                "user:u1",
                "user:u1:identities",
                "s3",
                "u1"
            ))
            .await
            .unwrap(),
        ClaimOidcOutcome::UidCollision
    );
    // Load of an unknown uid's identities is empty, not an error.
    assert_eq!(
        store.load_identities("nope").await.unwrap(),
        [] as [std::string::String; 0]
    );
}
