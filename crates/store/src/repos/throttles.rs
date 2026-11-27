//! Login throttle repo: the ephemeral failure counters in Valkey, plus the
//! window and cap constants the login policy reads and the snapshot the
//! counter reads return.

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

/// Window for `auth:fail:ip:{ip}` / `auth:fail:user:{name}` counters.
pub const LOGIN_FAIL_WINDOW_SECS: u64 = 900;
/// Failed attempts per IP per window before login is denied.
pub const LOGIN_MAX_FAILS_PER_IP: u64 = 10;
/// Failed attempts per username per window before login is denied.
pub const LOGIN_MAX_FAILS_PER_USER: u64 = 5;

/// One-shot login-throttle read: both failure counters plus their TTLs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThrottleSnapshot {
    /// `auth:fail:ip:{ip}` count; missing or expired keys read as zero.
    pub ip_fails: u64,
    /// `auth:fail:user:{name}` count; missing or expired keys read as zero.
    pub user_fails: u64,
    /// Remaining TTL of the IP counter; `None` when absent or TTL-less.
    pub ip_ttl: Option<i64>,
    /// Remaining TTL of the user counter; `None` when absent or TTL-less.
    pub user_ttl: Option<i64>,
}
