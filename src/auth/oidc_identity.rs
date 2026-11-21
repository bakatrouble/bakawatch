//! OIDC identity rows: the `user:identity:{provider}:{sub}` → uid link and
//! the `user:{uid}:identities` SET (`PLAN.md` §4, §2.8).
//!
//! Moved to [`bakasync_domain::identities`] (SYNC-203 step 2); this module
//! re-exports the constants, claim types, and [`OidcStore`] trait so
//! existing `crate::auth::oidc_identity::*` paths keep working. The Valkey
//! `impl` for [`Store`](crate::storage::valkey::Store) stays here.
//!
//! The provider label is the constant [`OIDC_PROVIDER`]: the config carries a
//! single IdP (`OIDC_ISSUER`), so one label is unambiguous within a
//! deployment. The identities SET member for an OIDC link is
//! [`OIDC_IDENTITY_MEMBER`]. Email is never read and never used to merge
//! accounts (account-takeover risk, §2.8): lookup is by `(provider, sub)`
//! only, and a login with no linked user creates a new account.

use crate::storage::valkey::{Store, keys};

pub use bakasync_domain::identities::{
    CLAIM_OIDC_SCRIPT, ClaimOidcOutcome, NewOidcAccount, OIDC_IDENTITY_MEMBER, OIDC_PROVIDER,
    OidcStore,
};

impl OidcStore for Store {
    async fn lookup_identity(
        &self,
        provider: &str,
        sub: &str,
    ) -> Result<Option<String>, Self::Error> {
        self.get(&format!("user:identity:{provider}:{sub}")).await
    }

    async fn claim_oidc_account(
        &self,
        new: NewOidcAccount<'_>,
    ) -> Result<ClaimOidcOutcome, Self::Error> {
        let identity_key = format!("user:identity:{}:{}", new.provider, new.subject);
        let n: i64 = self
            .eval(
                CLAIM_OIDC_SCRIPT,
                &[
                    new.name_key,
                    new.user_key,
                    new.identities_key,
                    identity_key.as_str(),
                    keys::user_index(),
                ],
                &[new.uid, new.username, new.created_at, OIDC_IDENTITY_MEMBER],
            )
            .await?;
        Ok(match n {
            1 => ClaimOidcOutcome::Created,
            0 => ClaimOidcOutcome::NameTaken,
            -1 => ClaimOidcOutcome::UidCollision,
            _ => ClaimOidcOutcome::IdentityTaken,
        })
    }

    async fn load_identities(&self, uid: &str) -> Result<Vec<String>, Self::Error> {
        self.smembers(&crate::storage::valkey::keys::user_identities(uid))
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::super::accounts::AccountStore;
    use super::*;

    use crate::test_support::KevyStore;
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
        assert!(row.password_hash.is_empty());
        assert_eq!(store.load_identities("u1").await.unwrap(), ["oidc"]);
    }

    #[tokio::test]
    async fn name_taken_identity_taken_and_uid_collision() {
        let store = KevyStore::default();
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
        assert!(store.load_identities("nope").await.unwrap().is_empty());
    }
}
