//! Valkey login-throttle counters on [`Store`].
//!
//! The trait, snapshot, and window constants stay in `crate::throttle`.

use crate::throttle::ThrottleSnapshot;
use crate::valkey::Store;

impl Store {
    pub(crate) async fn fail_count(&self, key: &str) -> Result<u64, crate::valkey::StoreError> {
        Ok(self
            .get(key)
            .await?
            .and_then(|v| v.parse().ok())
            .unwrap_or(0))
    }

    pub(crate) async fn fail_ttl(
        &self,
        key: &str,
    ) -> Result<Option<i64>, crate::valkey::StoreError> {
        self.ttl(key).await
    }

    pub(crate) async fn record_fail(
        &self,
        key: &str,
        ttl_secs: u64,
    ) -> Result<u64, crate::valkey::StoreError> {
        self.incr_with_ttl(key, ttl_secs).await
    }

    #[allow(
        clippy::cast_sign_loss,
        reason = "counters clamped non-negative; TTLs map negatives to None."
    )]
    pub(crate) async fn check_both(
        &self,
        ip_key: &str,
        user_key: &str,
    ) -> Result<ThrottleSnapshot, crate::valkey::StoreError> {
        // One round trip: both counters plus both TTLs. Negative TTLs
        // (missing key, or a key with no expiry) map to `None`.
        const SCRIPT: &str = r#"local a = redis.call("GET", KEYS[1])
local b = redis.call("GET", KEYS[2])
return {tonumber(a) or 0, tonumber(b) or 0, redis.call("TTL", KEYS[1]), redis.call("TTL", KEYS[2])}"#;
        let (ip, user, ip_ttl, user_ttl): (i64, i64, i64, i64) =
            self.eval(SCRIPT, &[ip_key, user_key], &[]).await?;
        Ok(ThrottleSnapshot {
            ip_fails: ip.max(0) as u64,
            user_fails: user.max(0) as u64,
            ip_ttl: (ip_ttl >= 0).then_some(ip_ttl),
            user_ttl: (user_ttl >= 0).then_some(user_ttl),
        })
    }

    #[allow(
        clippy::cast_sign_loss,
        reason = "INCR counts clamped non-negative; never negative."
    )]
    pub(crate) async fn record_both(
        &self,
        ip_key: &str,
        user_key: &str,
        ttl_secs: u64,
    ) -> Result<(u64, u64), crate::valkey::StoreError> {
        // One round trip: both INCRs, each EXPIREd only on creation so a
        // failure never extends the fixed window.
        const SCRIPT: &str = r#"local n1 = redis.call("INCR", KEYS[1])
if n1 == 1 then redis.call("EXPIRE", KEYS[1], ARGV[1]) end
local n2 = redis.call("INCR", KEYS[2])
if n2 == 1 then redis.call("EXPIRE", KEYS[2], ARGV[1]) end
return {n1, n2}"#;
        let ttl = ttl_secs.to_string();
        let (ip, user): (i64, i64) = self
            .eval(SCRIPT, &[ip_key, user_key], &[ttl.as_str()])
            .await?;
        Ok((ip.max(0) as u64, user.max(0) as u64))
    }
}
