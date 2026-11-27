//! Extract-lock and resolve-lease methods on [`Store`](crate::valkey::Store).
//!
//! The pure TTL and member helpers stay in `crate::repos::leases`.

use crate::valkey::scripts::{RELEASE_SCRIPT, RENEW_SCRIPT, TRACK_SCRIPT, UNTRACK_SCRIPT};
use crate::valkey::{Store, StoreError, keys};

impl Store {
    pub(crate) async fn try_acquire(
        &self,
        key: &str,
        token: &str,
        ttl_secs: u64,
    ) -> Result<bool, StoreError> {
        self.set_nx_with_ttl(key, token, ttl_secs).await
    }

    pub(crate) async fn renew(
        &self,
        key: &str,
        token: &str,
        ttl_secs: u64,
    ) -> Result<bool, StoreError> {
        let ttl = ttl_secs.to_string();
        let renewed: i64 = self
            .eval(RENEW_SCRIPT, &[key], &[token, ttl.as_str()])
            .await?;
        Ok(renewed == 1)
    }

    pub(crate) async fn release(&self, key: &str, token: &str) -> Result<(), StoreError> {
        let _: i64 = self.eval(RELEASE_SCRIPT, &[key], &[token]).await?;
        Ok(())
    }
}

impl Store {
    pub(crate) async fn write_lease(
        &self,
        key: &str,
        token: &str,
        ttl_secs: u64,
    ) -> Result<(), StoreError> {
        self.set_with_ttl(key, token, ttl_secs).await
    }

    pub(crate) async fn lease_owner(&self, key: &str) -> Result<Option<String>, StoreError> {
        self.get(key).await
    }

    pub(crate) async fn renew_lease(
        &self,
        key: &str,
        token: &str,
        ttl_secs: u64,
    ) -> Result<bool, StoreError> {
        self.renew(key, token, ttl_secs).await
    }

    pub(crate) async fn release_lease(&self, key: &str, token: &str) -> Result<(), StoreError> {
        self.release(key, token).await
    }

    pub(crate) async fn track_pending(
        &self,
        member: &str,
        set_ttl_secs: u64,
    ) -> Result<(), StoreError> {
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

    pub(crate) async fn untrack_pending(&self, member: &str) -> Result<(), StoreError> {
        let _: i64 = self
            .eval(UNTRACK_SCRIPT, &[keys::ytdlp_pending_resolves()], &[member])
            .await?;
        Ok(())
    }

    pub(crate) async fn pending_members(&self) -> Result<Vec<String>, StoreError> {
        self.smembers(keys::ytdlp_pending_resolves()).await
    }
}
