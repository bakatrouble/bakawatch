//! OIDC identity repository: the `(provider, subject)` links behind
//! [`IdentityRepo`].
//!
//! Implemented for [`SqlStore`](crate::sql::SqlStore); the
//! in-process `KevyStore` test backend implements the same trait over
//! the OIDC helpers
//! ([`OidcStore`](bakasync_domain::identities::OidcStore) and
//! [`OidcLinkStore`](bakasync_domain::identities::OidcLinkStore)).
//! The Valkey [`OidcStore`] impl for [`Store`](crate::valkey::Store) lives
//! here too: the trait is defined in `bakasync-domain`, so its `Store`
//! impl must live in the store crate.

use bakasync_domain::identities::{
    ClaimOidcOutcome, LinkOutcome, NewOidcAccount, OIDC_IDENTITY_MEMBER, OidcStore, UnlinkOutcome,
};

use crate::valkey::{Store, keys};

/// Atomic OIDC account-claim script: name wins (0), then uid collision
/// (-1), then a raced identity link (-2); otherwise the name, row,
/// identities entry, identity link, and `user:index` member are written
/// (1). Canonical home of the script previously shared through
/// `bakasync_domain::identities`.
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

/// OIDC link script: 0 when the identity already points at `uid`, -1 on a
/// cross-account conflict, else the link plus both index entries (1).
/// Canonical home of the script previously shared through
/// `bakasync_domain::identities`.
#[doc(hidden)]
pub const LINK_IDENTITY_SCRIPT: &str = r#"local existing = redis.call("GET", KEYS[2])
if existing then
  if existing == ARGV[2] then return 0 end
  return -1
end
redis.call("SET", KEYS[2], ARGV[2])
redis.call("SADD", KEYS[1], ARGV[1])
redis.call("SADD", KEYS[3], KEYS[2])
return 1"#;

/// Index-driven unlink script: scans the caller's own `user:{uid}:oidc` set
/// for this provider's identity row pointing at `uid` (owner re-checked),
/// and drops the row plus both index entries. Canonical home of the script
/// previously shared through `bakasync_domain::identities`.
#[doc(hidden)]
pub const UNLINK_IDENTITY_SCRIPT: &str = r#"local members = redis.call("SMEMBERS", KEYS[1])
for _, m in ipairs(members) do
  if string.sub(m, 1, string.len(ARGV[3])) == ARGV[3] then
    if redis.call("GET", m) == ARGV[2] then
      redis.call("DEL", m)
      redis.call("SREM", KEYS[1], m)
      redis.call("SREM", KEYS[2], ARGV[1])
      return 1
    end
  end
end
return 0"#;

/// Durable OIDC identity links: find and link/unlink an identity by
/// `(provider, subject)`, and list the identities linked to a uid. Valkey
/// types never appear in the signatures; the link outcomes are the existing
/// shared enums.
pub trait IdentityRepo: Sync {
    /// Backend error; any error fails the request (no silent fallback).
    /// `Send` because handlers hold the error across awaits, and handler
    /// futures must be `Send`.
    type Error: std::fmt::Debug + Send;

    /// `user:identity:{provider}:{sub}` → uid, or `None` when never linked.
    fn find_identity(
        &self,
        provider: &str,
        sub: &str,
    ) -> impl std::future::Future<Output = Result<Option<String>, Self::Error>> + Send;

    /// Attach `(provider, sub)` to `uid` (`Conflict` when taken by another
    /// uid; idempotent when already attached to `uid`).
    fn link_identity(
        &self,
        provider: &str,
        sub: &str,
        uid: &str,
    ) -> impl std::future::Future<Output = Result<LinkOutcome, Self::Error>> + Send;

    /// Drop the `(provider, *)` identity row pointing at `uid`
    /// (`NoLink` when nothing is linked).
    fn unlink_identity(
        &self,
        provider: &str,
        uid: &str,
    ) -> impl std::future::Future<Output = Result<UnlinkOutcome, Self::Error>> + Send;

    /// Members of `user:{uid}:identities` (login methods); empty when the
    /// row or set is absent.
    fn list_identities(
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
        self.smembers(&keys::user_identities(uid)).await
    }
}
