//! Store-backed login-throttle seam: [`ThrottleStore`] plus the Valkey and
//! SQL implementations.
//!
//! The trait, its snapshot, and the window/cap constants live here
//! together so both backends share one seam. The throttle policy
//! (evaluation, key builders, check/record helpers) lives in
//! `bakasync-api` (`ratelimit::throttle`), generic over [`ThrottleStore`].

use crate::sql::{SqlStore, SqlStoreError};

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

/// The `auth:fail:*` keys for one login attempt. The username is lowercased
/// so throttling stays case-insensitive.
#[must_use]
pub fn login_throttle_keys(client_ip: &str, username: &str) -> (String, String) {
    (
        crate::valkey::keys::auth_fail_ip(client_ip),
        crate::valkey::keys::auth_fail_user(&username.to_lowercase()),
    )
}

/// Counter backend for the login throttle. Implemented for [`Store`]
/// (Valkey `auth:fail:*` counters with TTL) and [`SqlStore`] (delegating to
/// the inner Valkey handle); tests use a fake.
pub trait ThrottleStore: Sync {
    /// Error type; the caller denies on any error (fail-closed).
    /// `Send` because handlers hold the error across awaits, and handler
    /// futures must be `Send`.
    type Error: std::fmt::Debug + Send;
    /// Current failure count; missing or expired keys read as zero.
    fn fail_count(
        &self,
        key: &str,
    ) -> impl std::future::Future<Output = Result<u64, Self::Error>> + Send;
    /// Remaining TTL in seconds, if the key has one.
    fn fail_ttl(
        &self,
        key: &str,
    ) -> impl std::future::Future<Output = Result<Option<i64>, Self::Error>> + Send;
    /// Atomically increment, setting the TTL only on creation.
    fn record_fail(
        &self,
        key: &str,
        ttl_secs: u64,
    ) -> impl std::future::Future<Output = Result<u64, Self::Error>> + Send;
    /// One-shot read of both failure counters plus their TTLs. The default
    /// runs the single-key reads (skipping the TTLs while both counters
    /// are below cap, as before); [`Store`] serves it with one Lua step.
    fn check_both(
        &self,
        ip_key: &str,
        user_key: &str,
    ) -> impl std::future::Future<Output = Result<ThrottleSnapshot, Self::Error>> + Send {
        async move {
            let ip_fails = self.fail_count(ip_key).await?;
            let user_fails = self.fail_count(user_key).await?;
            if ip_fails < LOGIN_MAX_FAILS_PER_IP && user_fails < LOGIN_MAX_FAILS_PER_USER {
                return Ok(ThrottleSnapshot {
                    ip_fails,
                    user_fails,
                    ip_ttl: None,
                    user_ttl: None,
                });
            }
            Ok(ThrottleSnapshot {
                ip_fails,
                user_fails,
                ip_ttl: self.fail_ttl(ip_key).await?,
                user_ttl: self.fail_ttl(user_key).await?,
            })
        }
    }
    /// Atomically bump both counters (fixed window, TTL set only on
    /// creation), returning `(ip, user)`. The default runs the two
    /// single-key increments; [`Store`] serves it with one Lua step.
    fn record_both(
        &self,
        ip_key: &str,
        user_key: &str,
        ttl_secs: u64,
    ) -> impl std::future::Future<Output = Result<(u64, u64), Self::Error>> + Send {
        async move {
            let ip = self.record_fail(ip_key, ttl_secs).await?;
            let user = self.record_fail(user_key, ttl_secs).await?;
            Ok((ip, user))
        }
    }
}

impl ThrottleStore for SqlStore {
    type Error = SqlStoreError;

    async fn fail_count(&self, key: &str) -> Result<u64, Self::Error> {
        ThrottleStore::fail_count(self.valkey()?, key)
            .await
            .map_err(SqlStoreError::from)
    }

    async fn fail_ttl(&self, key: &str) -> Result<Option<i64>, Self::Error> {
        ThrottleStore::fail_ttl(self.valkey()?, key)
            .await
            .map_err(SqlStoreError::from)
    }

    async fn record_fail(&self, key: &str, ttl_secs: u64) -> Result<u64, Self::Error> {
        ThrottleStore::record_fail(self.valkey()?, key, ttl_secs)
            .await
            .map_err(SqlStoreError::from)
    }

    async fn check_both(
        &self,
        ip_key: &str,
        user_key: &str,
    ) -> Result<ThrottleSnapshot, Self::Error> {
        ThrottleStore::check_both(self.valkey()?, ip_key, user_key)
            .await
            .map_err(SqlStoreError::from)
    }

    async fn record_both(
        &self,
        ip_key: &str,
        user_key: &str,
        ttl_secs: u64,
    ) -> Result<(u64, u64), Self::Error> {
        ThrottleStore::record_both(self.valkey()?, ip_key, user_key, ttl_secs)
            .await
            .map_err(SqlStoreError::from)
    }
}
