//! OIDC identity rows: the `user:identity:{provider}:{sub}` → uid link and
//! the `user:{uid}:identities` SET (`PLAN.md` §4, §2.8).
//!
//! The provider label is the constant [`OIDC_PROVIDER`]: the config carries a
//! single IdP (`OIDC_ISSUER`), so one label is unambiguous within a
//! deployment. The identities SET member for an OIDC link is
//! [`OIDC_IDENTITY_MEMBER`]. Email is never read and never used to merge
//! accounts (account-takeover risk, §2.8): lookup is by `(provider, sub)`
//! only, and a login with no linked user creates a new account.
//!
//! [`OidcStore`] extends [`AccountStore`](super::accounts::AccountStore)
//! (one shared backend error type) and is implemented for
//! [`Store`](crate::storage::valkey::Store) (atomic Lua); tests use the in-process test backend.

#[cfg(test)]
#[allow(dead_code)]
#[allow(clippy::duplicate_mod)]
#[path = "../../tests/support/kevy_store.rs"]
mod kevy_store;
use super::accounts::AccountStore;
use crate::storage::valkey::{Store, keys};

/// Provider label used in `user:identity:{provider}:{sub}`.
pub const OIDC_PROVIDER: &str = "oidc";
/// Identities SET member recorded for an OIDC link.
pub const OIDC_IDENTITY_MEMBER: &str = "oidc";

/// Inputs for one atomic OIDC account claim
/// ([`OidcStore::claim_oidc_account`]).
#[derive(Debug, Clone, Copy)]
pub struct NewOidcAccount<'a> {
    /// `user:name:{lowercase}` key (lowercased by the caller).
    pub name_key: &'a str,
    /// `user:{uid}` key.
    pub user_key: &'a str,
    /// `user:{uid}:identities` key.
    pub identities_key: &'a str,
    /// OIDC provider label ([`OIDC_PROVIDER`]).
    pub provider: &'a str,
    /// OIDC subject (`sub` claim).
    pub subject: &'a str,
    /// Fresh random uid.
    pub uid: &'a str,
    /// Username derived from the ID token claims.
    pub username: &'a str,
    /// Unix seconds at creation.
    pub created_at: &'a str,
}

/// Atomic OIDC account-claim script, shared by [`Store`] and the
/// in-process `KevyStore` test backend: name wins (0), then uid collision
/// (-1), then a raced identity link (-2); otherwise the name, row,
/// identities entry, identity link, and `user:index` member are written
/// (1).
#[doc(hidden)]
pub const CLAIM_OIDC_SCRIPT: &str = r#"if redis.call("EXISTS", KEYS[1]) == 1 then return 0 end
if redis.call("EXISTS", KEYS[2]) == 1 then return -1 end
if redis.call("EXISTS", KEYS[4]) == 1 then return -2 end
redis.call("SET", KEYS[1], ARGV[1])
redis.call("HSET", KEYS[2], "username", ARGV[2], "password_hash", "", "site_role", "user", "disabled", "false", "created_at", ARGV[3])
redis.call("SADD", KEYS[3], ARGV[4])
redis.call("SET", KEYS[4], ARGV[1])
redis.call("SADD", KEYS[5], ARGV[1])
return 1"#;

/// Outcome of an atomic OIDC account claim.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaimOidcOutcome {
    /// Name, user row, identity link, and identities entry were all written.
    Created,
    /// `user:name:{lowercase}` already exists; nothing was written.
    NameTaken,
    /// The fresh uid collided with an existing `user:{uid}` row; the caller
    /// retries with a new uid.
    UidCollision,
    /// `user:identity:{provider}:{sub}` already links elsewhere (a
    /// concurrent login won the race); the caller re-reads the link.
    IdentityTaken,
}

/// Valkey backend for OIDC identity rows. Extends [`AccountStore`] so
/// handlers bound on one trait see one backend error type. Implemented for
/// [`Store`]; tests use the in-process test backend.
pub trait OidcStore: AccountStore {
    /// `user:identity:{provider}:{sub}` → uid, or `None` when never linked.
    fn lookup_identity(
        &self,
        provider: &str,
        sub: &str,
    ) -> impl std::future::Future<Output = Result<Option<String>, Self::Error>> + Send;
    /// Atomically claim `name_key` for `uid`, create the user row with an
    /// empty password hash (OIDC-only, no password set), and link the
    /// identity. Returns [`ClaimOidcOutcome::NameTaken`] on a taken name,
    /// [`ClaimOidcOutcome::IdentityTaken`] on a raced link.
    fn claim_oidc_account(
        &self,
        new: NewOidcAccount<'_>,
    ) -> impl std::future::Future<Output = Result<ClaimOidcOutcome, Self::Error>> + Send;
    /// Members of `user:{uid}:identities` (login methods); empty when the
    /// row or set is absent.
    fn load_identities(
        &self,
        uid: &str,
    ) -> impl std::future::Future<Output = Result<Vec<String>, Self::Error>> + Send;
}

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

    use super::kevy_store::KevyStore;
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
