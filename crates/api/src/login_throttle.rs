//! Store-backed login throttle.
//!
//! The throttle policy (evaluation, key builders, and the check/record
//! helpers) stays here, generic over the [`ThrottleStore`] trait from
//! [`bakasync_store::throttle`].
//!
//! A request body (username) is awkward to key a `tower-governor` layer on,
//! so login throttling is a plain function the auth handler calls:
//! [`check_login_throttle`] reads the `auth:fail:ip:{ip}` and
//! `auth:fail:user:{name}` counters, [`record_login_failure`] bumps them.
//! Both counters share [`LOGIN_FAIL_WINDOW_SECS`] (fixed window, set only on
//! creation, so failures never extend the window). On any store error the
//! caller must deny: an unreadable store cannot enforce quotas (fail-closed).

use bakasync_store::throttle::{
    LOGIN_FAIL_WINDOW_SECS, LOGIN_MAX_FAILS_PER_IP, LOGIN_MAX_FAILS_PER_USER, ThrottleStore,
    login_throttle_keys,
};

/// Outcome of [`check_login_throttle`]. On `Err` the caller must deny:
/// an unreadable store means quotas cannot be enforced (fail-closed).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThrottleDecision {
    /// Whether the login attempt may proceed.
    pub allowed: bool,
    /// Seconds to wait before retrying; zero when allowed.
    pub retry_after_secs: u64,
}

/// Pure throttle evaluation, shared by [`check_login_throttle`] and tests.
#[must_use]
#[allow(clippy::cast_sign_loss)] // TTLs filtered positive above; never negative.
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
        .map_or(LOGIN_FAIL_WINDOW_SECS, |ttl| ttl as u64)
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
    use super::*;

    use bakasync_store::test_helpers::connect_test_store;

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
        let store = connect_test_store().await.expect("connect to Valkey");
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
