use bakawatch_store::repos::leases::*;

#[test]
fn pending_member_round_trip() {
    assert_eq!(encode_pending_member("r1", "i9"), "r1\ti9");
    assert_eq!(
        parse_pending_member("r1\ti9"),
        Some(("r1".to_owned(), "i9".to_owned()))
    );
    for bad in ["no-tab", "\ti", "r\t", "", "\t"] {
        assert_eq!(parse_pending_member(bad), None, "member={bad:?}");
    }
}

#[test]
fn lock_ttl_formula_table() {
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
    assert_eq!(extract_failover_wait_ms(30_000), 75_000);
    assert_eq!(reclaim_interval_ms(30_000), 10_000);
    assert_eq!(reclaim_interval_ms(10_000), 5_000);
    assert_eq!(RESOLVE_ABANDONED, "resolve_abandoned");
}
