//! [`LockBackend`] and [`LeaseBackend`] implementations for [`Store`].
//!
//! Moved from the monolith (SYNC-205 step 4): the Valkey impls used to live
//! at `crate::media::ytdlp::lock` and `crate::media::ytdlp::lease`. The
//! traits, scripts, and helpers live in [`bakasync_domain::leases`]; only
//! the `Store` impls move here, because trait impls must live in the
//! defining crate. Lock/lease policy (single-flight, resolve leases) stays
//! in the monolith, generic over these traits.

use bakasync_domain::leases::{LeaseBackend, LockBackend, RELEASE_SCRIPT, RENEW_SCRIPT};

use crate::valkey::{Store, StoreError, keys};
use bakasync_domain::leases::{TRACK_SCRIPT, UNTRACK_SCRIPT};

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
