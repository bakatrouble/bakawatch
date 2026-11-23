//! Login throttle repo: the ephemeral failure counters in Valkey.

use crate::throttle::ThrottleSnapshot;
use crate::valkey;

/// Login throttle repo, ephemeral in Valkey.
#[derive(Clone, Debug)]
pub struct ThrottlesRepo {
    pub(crate) cache: valkey::Store,
}

impl ThrottlesRepo {
    /// Current failure count; missing or expired keys read as zero.
    ///
    /// # Errors
    ///
    /// A Valkey failure (the caller denies, fail-closed).
    pub async fn fail_count(&self, key: &str) -> Result<u64, valkey::StoreError> {
        self.cache.fail_count(key).await
    }

    /// Remaining TTL in seconds, if the key has one.
    ///
    /// # Errors
    ///
    /// A Valkey failure.
    pub async fn fail_ttl(&self, key: &str) -> Result<Option<i64>, valkey::StoreError> {
        self.cache.fail_ttl(key).await
    }

    /// Atomically increment, setting the TTL only on creation.
    ///
    /// # Errors
    ///
    /// A Valkey failure.
    pub async fn record_fail(&self, key: &str, ttl_secs: u64) -> Result<u64, valkey::StoreError> {
        self.cache.record_fail(key, ttl_secs).await
    }

    /// One-shot read of both failure counters plus their TTLs.
    ///
    /// # Errors
    ///
    /// A Valkey failure.
    pub async fn check_both(
        &self,
        ip_key: &str,
        user_key: &str,
    ) -> Result<ThrottleSnapshot, valkey::StoreError> {
        self.cache.check_both(ip_key, user_key).await
    }

    /// Atomically bump both counters, returning `(ip, user)`.
    ///
    /// # Errors
    ///
    /// A Valkey failure.
    pub async fn record_both(
        &self,
        ip_key: &str,
        user_key: &str,
        ttl_secs: u64,
    ) -> Result<(u64, u64), valkey::StoreError> {
        self.cache.record_both(ip_key, user_key, ttl_secs).await
    }
}
