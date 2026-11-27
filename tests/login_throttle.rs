//! Login throttle against the live Valkey: the per-IP and per-user caps,
//! independent counters, and the one-round-trip batch API.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented,
    reason = "test code: panics and dbg output are the failure report"
)]
// Test-only crate: tests fail loudly on bugs instead of threading typed
// errors everywhere (see `Cargo.toml [lints]`).

use bakawatch_auth::throttle::{
    check_login_throttle, evaluate_login_throttle, record_login_failure,
};
use bakawatch_store::repos::throttles::{
    LOGIN_FAIL_WINDOW_SECS, LOGIN_MAX_FAILS_PER_IP, LOGIN_MAX_FAILS_PER_USER,
};
use bakawatch_store::test_helpers::live_store;
use bakawatch_store::valkey::keys::login_throttle_keys;

#[tokio::test]
async fn login_allows_below_cap_and_denies_at_cap() {
    let store = live_store().await;
    let throttles = &store;
    let decision = check_login_throttle(throttles, "203.0.113.5", "alice")
        .await
        .unwrap();
    assert!(decision.allowed);

    for _ in 0..LOGIN_MAX_FAILS_PER_IP {
        record_login_failure(throttles, "203.0.113.5", "alice")
            .await
            .unwrap();
    }
    let decision = check_login_throttle(throttles, "203.0.113.5", "alice")
        .await
        .unwrap();
    assert!(!decision.allowed);
    assert!(decision.retry_after_secs > 0);
    assert!(decision.retry_after_secs <= LOGIN_FAIL_WINDOW_SECS);
}

#[tokio::test]
async fn login_ip_and_user_counters_are_independent() {
    let store = live_store().await;
    let throttles = &store;
    for _ in 0..LOGIN_MAX_FAILS_PER_USER {
        record_login_failure(throttles, "203.0.113.6", "bob")
            .await
            .unwrap();
    }
    // Same username from another IP is still denied (per-user cap hit).
    let denied = check_login_throttle(throttles, "203.0.113.99", "bob")
        .await
        .unwrap();
    assert!(!denied.allowed);
    // Same IP with another username is still allowed (IP cap not hit).
    let allowed = check_login_throttle(throttles, "203.0.113.6", "carol")
        .await
        .unwrap();
    assert!(allowed.allowed);
}

#[tokio::test]
async fn batch_api_keeps_thresholds_and_windows() {
    // Same caps through the one-round-trip API: 10 IP failures deny
    // even a fresh username, while 9 do not.
    let store = live_store().await;
    let throttles = &store;
    let (ip_key, user_key) = login_throttle_keys("203.0.113.7", "dave");
    for expected in 1..=LOGIN_MAX_FAILS_PER_IP {
        let (ip, user) = throttles
            .throttles
            .record_both(&ip_key, &user_key, LOGIN_FAIL_WINDOW_SECS)
            .await
            .unwrap();
        assert_eq!((ip, user), (expected, expected));
    }
    let (_, fresh_user) = login_throttle_keys("203.0.113.7", "erin");
    let s = throttles
        .throttles
        .check_both(&ip_key, &fresh_user)
        .await
        .unwrap();
    assert_eq!((s.ip_fails, s.user_fails), (LOGIN_MAX_FAILS_PER_IP, 0));
    assert!(
        !evaluate_login_throttle(s.ip_fails, s.user_fails, s.ip_ttl, s.user_ttl).allowed,
        "capped IP denies a fresh username"
    );
}
