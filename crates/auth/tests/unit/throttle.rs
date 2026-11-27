use bakawatch_auth::throttle::*;

use bakawatch_store::repos::throttles::LOGIN_MAX_FAILS_PER_USER;
use bakawatch_store::test_helpers::live_store;
use bakawatch_store::valkey::keys::login_throttle_keys;

#[test]
fn login_username_key_is_case_insensitive() {
    assert_eq!(
        login_throttle_keys("1.2.3.4", "ALICE"),
        login_throttle_keys("1.2.3.4", "alice")
    );
}

#[tokio::test]
async fn login_throttle_live_valkey() {
    // Fresh keyspace per test: no pre-clean needed.
    let store = live_store().await;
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

    let before = check_login_throttle(&store, &ip, &user).await.unwrap();
    assert!(before.allowed);

    for _ in 0..LOGIN_MAX_FAILS_PER_USER {
        record_login_failure(&store, &ip, &user).await.unwrap();
    }
    let denied = check_login_throttle(&store, &ip, &user).await.unwrap();
    assert!(!denied.allowed, "per-user cap must deny");
    assert!(denied.retry_after_secs > 0);
}
