//! [`LockBackend`] and [`LeaseBackend`] implementations for [`Store`].
//!
//! Moved from the monolith (SYNC-205 step 4): the Valkey impls used to live
//! at `crate::media::ytdlp::lock` and `crate::media::ytdlp::lease`. The
//! traits, scripts, and helpers live in [`bakasync_domain::leases`]; only
//! the `Store` impls move here, because trait impls must live in the
//! defining crate. Lock/lease policy (single-flight, resolve leases) stays
//! in the monolith, generic over these traits.

use bakasync_domain::leases::{LeaseBackend, LockBackend};

use crate::valkey::{Store, StoreError, keys};

/// Lua: renew the TTL only when `token` still owns the lock. Canonical home
/// of the script previously shared through `bakasync_domain::leases`.
#[doc(hidden)]
pub const RENEW_SCRIPT: &str = r#"
if redis.call("GET", KEYS[1]) == ARGV[1] then
  return redis.call("EXPIRE", KEYS[1], ARGV[2])
end
return 0
"#;

/// Lua: delete the lock only when `token` still owns it. Canonical home of
/// the script previously shared through `bakasync_domain::leases`.
#[doc(hidden)]
pub const RELEASE_SCRIPT: &str = r#"
if redis.call("GET", KEYS[1]) == ARGV[1] then
  return redis.call("DEL", KEYS[1])
end
return 0
"#;

/// Lua: `SADD` the member, then refresh the SET TTL (best-effort reclaim
/// index; the lease key itself is the liveness signal). Canonical home of
/// the script previously shared through `bakasync_domain::leases`.
#[doc(hidden)]
pub const TRACK_SCRIPT: &str = r#"
redis.call("SADD", KEYS[1], ARGV[1])
redis.call("EXPIRE", KEYS[1], ARGV[2])
return 1
"#;

/// Lua: `SREM` the member. Canonical home of the script previously shared
/// through `bakasync_domain::leases`.
#[doc(hidden)]
pub const UNTRACK_SCRIPT: &str = r#"return redis.call("SREM", KEYS[1], ARGV[1])"#;

impl LockBackend for Store {
    type Error = StoreError;

    async fn try_acquire(&self, key: &str, token: &str, ttl_secs: u64) -> Result<bool, StoreError> {
        self.set_nx_with_ttl(key, token, ttl_secs).await
    }

    async fn renew(&self, key: &str, token: &str, ttl_secs: u64) -> Result<bool, StoreError> {
        let ttl = ttl_secs.to_string();
        let renewed: i64 = self
            .eval(RENEW_SCRIPT, &[key], &[token, ttl.as_str()])
            .await?;
        Ok(renewed == 1)
    }

    async fn release(&self, key: &str, token: &str) -> Result<(), StoreError> {
        let _: i64 = self.eval(RELEASE_SCRIPT, &[key], &[token]).await?;
        Ok(())
    }
}

impl LeaseBackend for Store {
    async fn write_lease(&self, key: &str, token: &str, ttl_secs: u64) -> Result<(), StoreError> {
        self.set_with_ttl(key, token, ttl_secs).await
    }

    async fn lease_owner(&self, key: &str) -> Result<Option<String>, StoreError> {
        self.get(key).await
    }

    async fn renew_lease(&self, key: &str, token: &str, ttl_secs: u64) -> Result<bool, StoreError> {
        LockBackend::renew(self, key, token, ttl_secs).await
    }

    async fn release_lease(&self, key: &str, token: &str) -> Result<(), StoreError> {
        LockBackend::release(self, key, token).await
    }

    async fn track_pending(&self, member: &str, set_ttl_secs: u64) -> Result<(), StoreError> {
        let ttl = set_ttl_secs.to_string();
        let _: i64 = self
            .eval(
                TRACK_SCRIPT,
                &[keys::ytdlp_pending_resolves()],
                &[member, ttl.as_str()],
            )
            .await?;
        Ok(())
    }

    async fn untrack_pending(&self, member: &str) -> Result<(), StoreError> {
        let _: i64 = self
            .eval(UNTRACK_SCRIPT, &[keys::ytdlp_pending_resolves()], &[member])
            .await?;
        Ok(())
    }

    async fn pending_members(&self) -> Result<Vec<String>, StoreError> {
        self.smembers(keys::ytdlp_pending_resolves()).await
    }
}
