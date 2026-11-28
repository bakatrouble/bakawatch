use bakawatch_store::repos::leases::*;

use std::time::Duration;

use bakawatch_store::valkey::keys;

#[test]
fn lock_ttl_formula_table() {
    // Port of `derivedLockHeartbeatTtlSeconds`: ceil(ms/2000)+5 in 10–30.
    let cases = [
        (0, 10),
        (1_000, 10),
        (5_000, 10),
        (10_000, 10),
        (20_000, 15),
        (30_000, 20),
        (60_000, 30),
        (120_000, 30),
        (u64::MAX, 30),
    ];
    for (timeout_ms, expected) in cases {
        assert_eq!(
            lock_heartbeat_ttl_secs(timeout_ms),
            expected,
            "timeout_ms={timeout_ms}"
        );
    }
    // Failover budget: 2 x timeout + 15 s.
    assert_eq!(extract_failover_wait_ms(30_000), 75_000);
    assert_eq!(extract_failover_wait_ms(0), 15_000);
    // Heartbeat tick: TTL/3, floored at 1 s.
    assert_eq!(heartbeat_interval(20), Duration::from_millis(6_666));
    assert_eq!(heartbeat_interval(10), Duration::from_millis(3_333));
    assert_eq!(heartbeat_interval(1), Duration::from_millis(1_000));
}

/// Live Valkey round-trip on a fresh keyspace. Needs `VALKEY_TEST_URL`
/// (the test helper panics when it is unset).
#[tokio::test]
async fn live_valkey_lock_roundtrip() {
    let leases = bakawatch_store::test_helpers::live_store().await.leases;
    let hash = format!("live-{}", std::process::id());
    let key = keys::ytdlp_lock(&hash);
    let ttl = lock_heartbeat_ttl_secs(30_000);
    assert!(leases.try_acquire(&key, "a", ttl).await.expect("acquire"));
    assert!(
        !leases
            .try_acquire(&key, "b", ttl)
            .await
            .expect("re-acquire")
    );
    assert!(leases.renew(&key, "a", ttl).await.expect("renew"));
    assert!(!leases.renew(&key, "b", ttl).await.expect("foreign renew"));
    leases.release(&key, "a").await.expect("release");
    assert!(
        leases
            .try_acquire(&key, "b", ttl)
            .await
            .expect("after release")
    );
    leases.release(&key, "b").await.expect("cleanup release");
}
