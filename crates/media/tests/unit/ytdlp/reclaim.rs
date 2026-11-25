use bakawatch_media::ytdlp::reclaim::*;

#[test]
fn reclaim_interval_table() {
    // Port of `derivedResolveReclaimIntervalMs`: max(5 s, ttl * 500 ms).
    assert_eq!(reclaim_interval_ms(30_000), 10_000);
    assert_eq!(reclaim_interval_ms(10_000), 5_000);
    assert_eq!(reclaim_interval_ms(1_000), 5_000);
    assert_eq!(RESOLVE_ABANDONED, "resolve_abandoned");
}
