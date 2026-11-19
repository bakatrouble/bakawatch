//! Store-backed login throttle (PLAN §2.7, §4).
//!
//! A request body (username) is awkward to key a `tower-governor` layer on,
//! so login throttling is a plain function the auth handler calls:
//! [`check_login_throttle`] reads the `auth:fail:ip:{ip}` and
//! `auth:fail:user:{name}` counters, [`record_login_failure`] bumps them.
//! Both counters share [`LOGIN_FAIL_WINDOW_SECS`] (fixed window, set only on
//! creation, so failures never extend the window). On any store error the
//! caller must deny: an unreadable store cannot enforce quotas (fail-closed).

use crate::storage::valkey::Store;

/// Window for `auth:fail:ip:{ip}` / `auth:fail:user:{name}` counters.
pub const LOGIN_FAIL_WINDOW_SECS: u64 = 900;
/// Failed attempts per IP per window before login is denied.
pub const LOGIN_MAX_FAILS_PER_IP: u64 = 10;
/// Failed attempts per username per window before login is denied.
pub const LOGIN_MAX_FAILS_PER_USER: u64 = 5;

/// Outcome of [`check_login_throttle`]. On `Err` the caller must deny:
/// an unreadable store means quotas cannot be enforced (fail-closed).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThrottleDecision {
    /// Whether the login attempt may proceed.
    pub allowed: bool,
    /// Seconds to wait before retrying; zero when allowed.
    pub retry_after_secs: u64,
}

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

/// Counter backend for the login throttle. Implemented for [`Store`]
/// (Valkey `auth:fail:*` counters with TTL); tests use a fake.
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

impl ThrottleStore for Store {
    type Error = crate::storage::valkey::StoreError;

    async fn fail_count(&self, key: &str) -> Result<u64, Self::Error> {
        Ok(self
            .get(key)
            .await?
            .and_then(|v| v.parse().ok())
            .unwrap_or(0))
    }

    async fn fail_ttl(&self, key: &str) -> Result<Option<i64>, Self::Error> {
        self.ttl(key).await
    }

    async fn record_fail(&self, key: &str, ttl_secs: u64) -> Result<u64, Self::Error> {
        self.incr_with_ttl(key, ttl_secs).await
    }

    async fn check_both(
        &self,
        ip_key: &str,
        user_key: &str,
    ) -> Result<ThrottleSnapshot, Self::Error> {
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

    async fn record_both(
        &self,
        ip_key: &str,
        user_key: &str,
        ttl_secs: u64,
    ) -> Result<(u64, u64), Self::Error> {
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

/// The `auth:fail:*` keys for one login attempt. The username is lowercased
/// so throttling stays case-insensitive per §2.8.
pub fn login_throttle_keys(client_ip: &str, username: &str) -> (String, String) {
    (
        crate::storage::valkey::keys::auth_fail_ip(client_ip),
        crate::storage::valkey::keys::auth_fail_user(&username.to_lowercase()),
    )
}

/// Pure throttle evaluation, shared by [`check_login_throttle`] and tests.
pub fn evaluate_login_throttle(
    ip_fails: u64,
    user_fails: u64,
    ip_ttl_secs: Option<i64>,
    user_ttl_secs: Option<i64>,
) -> ThrottleDecision {
    if ip_fails < LOGIN_MAX_FAILS_PER_IP && user_fails < LOGIN_MAX_FAILS_PER_USER {
        return ThrottleDecision {
            allowed: true,
            retry_after_secs: 0,
        };
    }
    let retry = [ip_ttl_secs, user_ttl_secs]
        .into_iter()
        .flatten()
        .filter(|ttl| *ttl > 0)
        .max()
        .map(|ttl| ttl as u64)
        .unwrap_or(LOGIN_FAIL_WINDOW_SECS)
        .max(1);
    ThrottleDecision {
        allowed: false,
        retry_after_secs: retry,
    }
}

/// Deny when the IP or username failure counter reached its cap.
/// Returns the longest remaining counter TTL as `retry_after_secs`.
/// One backend round trip (both counters plus both TTLs in one script).
pub async fn check_login_throttle<S: ThrottleStore>(
    store: &S,
    client_ip: &str,
    username: &str,
) -> Result<ThrottleDecision, S::Error> {
    let (ip_key, user_key) = login_throttle_keys(client_ip, username);
    let snapshot = store.check_both(&ip_key, &user_key).await?;
    Ok(evaluate_login_throttle(
        snapshot.ip_fails,
        snapshot.user_fails,
        snapshot.ip_ttl,
        snapshot.user_ttl,
    ))
}

/// Record one failed login against both the IP and username counters.
/// One backend round trip (both INCRs in one script).
pub async fn record_login_failure<S: ThrottleStore>(
    store: &S,
    client_ip: &str,
    username: &str,
) -> Result<(u64, u64), S::Error> {
    let (ip_key, user_key) = login_throttle_keys(client_ip, username);
    store
        .record_both(&ip_key, &user_key, LOGIN_FAIL_WINDOW_SECS)
        .await
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::convert::Infallible;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    use super::*;

    /// In-memory fake for [`ThrottleStore`]: counts with fixed-window expiry.
    #[derive(Default)]
    struct FakeThrottleStore {
        inner: Mutex<HashMap<String, (u64, Instant)>>,
    }

    impl ThrottleStore for FakeThrottleStore {
        type Error = Infallible;

        async fn fail_count(&self, key: &str) -> Result<u64, Infallible> {
            let guard = self.inner.lock().unwrap();
            match guard.get(key) {
                Some((n, exp)) if *exp > Instant::now() => Ok(*n),
                _ => Ok(0),
            }
        }

        async fn fail_ttl(&self, key: &str) -> Result<Option<i64>, Infallible> {
            let guard = self.inner.lock().unwrap();
            match guard.get(key) {
                Some((_, exp)) => {
                    let left = exp.saturating_duration_since(Instant::now());
                    Ok((left > Duration::ZERO).then_some(left.as_secs().max(1) as i64))
                }
                None => Ok(None),
            }
        }

        async fn record_fail(&self, key: &str, ttl_secs: u64) -> Result<u64, Infallible> {
            let mut guard = self.inner.lock().unwrap();
            let now = Instant::now();
            let fresh = match guard.get(key) {
                Some((_, exp)) => *exp <= now,
                None => true,
            };
            if fresh {
                guard.insert(key.to_owned(), (1, now + Duration::from_secs(ttl_secs)));
                Ok(1)
            } else {
                let entry = guard.get_mut(key).unwrap();
                entry.0 += 1;
                Ok(entry.0)
            }
        }
    }

    #[tokio::test]
    async fn login_allows_below_cap_and_denies_at_cap() {
        let store = FakeThrottleStore::default();
        let decision = check_login_throttle(&store, "203.0.113.5", "alice")
            .await
            .unwrap();
        assert!(decision.allowed);

        for _ in 0..LOGIN_MAX_FAILS_PER_IP {
            record_login_failure(&store, "203.0.113.5", "alice")
                .await
                .unwrap();
        }
        let decision = check_login_throttle(&store, "203.0.113.5", "alice")
            .await
            .unwrap();
        assert!(!decision.allowed);
        assert!(decision.retry_after_secs > 0);
        assert!(decision.retry_after_secs <= LOGIN_FAIL_WINDOW_SECS);
    }

    #[tokio::test]
    async fn login_ip_and_user_counters_are_independent() {
        let store = FakeThrottleStore::default();
        for _ in 0..LOGIN_MAX_FAILS_PER_USER {
            record_login_failure(&store, "203.0.113.6", "bob")
                .await
                .unwrap();
        }
        // Same username from another IP is still denied (per-user cap hit).
        let denied = check_login_throttle(&store, "203.0.113.99", "bob")
            .await
            .unwrap();
        assert!(!denied.allowed);
        // Same IP with another username is still allowed (IP cap not hit).
        let allowed = check_login_throttle(&store, "203.0.113.6", "carol")
            .await
            .unwrap();
        assert!(allowed.allowed);
    }

    #[tokio::test]
    async fn batch_api_keeps_thresholds_and_windows() {
        // Same caps through the one-round-trip API: 10 IP failures deny
        // even a fresh username, while 9 do not.
        let store = FakeThrottleStore::default();
        let (ip_key, user_key) = login_throttle_keys("203.0.113.7", "dave");
        for expected in 1..=LOGIN_MAX_FAILS_PER_IP {
            let (ip, user) = store
                .record_both(&ip_key, &user_key, LOGIN_FAIL_WINDOW_SECS)
                .await
                .unwrap();
            assert_eq!((ip, user), (expected, expected));
        }
        let (_, fresh_user) = login_throttle_keys("203.0.113.7", "erin");
        let s = store.check_both(&ip_key, &fresh_user).await.unwrap();
        assert_eq!((s.ip_fails, s.user_fails), (LOGIN_MAX_FAILS_PER_IP, 0));
        assert!(
            !evaluate_login_throttle(s.ip_fails, s.user_fails, s.ip_ttl, s.user_ttl).allowed,
            "capped IP denies a fresh username"
        );
    }

    #[test]
    fn login_username_key_is_case_insensitive() {
        assert_eq!(
            login_throttle_keys("1.2.3.4", "ALICE"),
            login_throttle_keys("1.2.3.4", "alice")
        );
    }

    #[tokio::test]
    #[ignore = "needs Valkey at VALKEY_TEST_URL (docker run valkey/valkey:9.1-alpine)"]
    async fn login_throttle_live_valkey() {
        let url = std::env::var("VALKEY_TEST_URL").expect("VALKEY_TEST_URL must be set");
        let store = Store::connect(&url).await.expect("connect to Valkey");
        let tag = format!(
            "t15-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let ip = format!("203.0.113.{}.{}", tag.len() % 250 + 1, 1);
        let user = format!("t15-user-{tag}");

        let (ip_key, user_key) = login_throttle_keys(&ip, &user);
        store.del(&ip_key).await.unwrap();
        store.del(&user_key).await.unwrap();

        let before = check_login_throttle(&store, &ip, &user).await.unwrap();
        assert!(before.allowed);

        for _ in 0..LOGIN_MAX_FAILS_PER_USER {
            record_login_failure(&store, &ip, &user).await.unwrap();
        }
        let denied = check_login_throttle(&store, &ip, &user).await.unwrap();
        assert!(!denied.allowed, "per-user cap must deny");
        assert!(denied.retry_after_secs > 0);

        store.del(&ip_key).await.unwrap();
        store.del(&user_key).await.unwrap();
    }
}
