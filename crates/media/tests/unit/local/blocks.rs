use bakawatch_media::local::blocks::*;

#[test]
fn block_starts_align_to_256kib() {
    assert_eq!(block_start_for(0), 0);
    assert_eq!(block_start_for(262_143), 0);
    assert_eq!(block_start_for(262_144), 262_144);
    assert_eq!(block_start_for(600_000), 524_288);
}

#[test]
fn range_cover_lists_every_block_once() {
    assert_eq!(blocks_for_range(0, 99), vec![0]);
    assert_eq!(blocks_for_range(0, 262_144), vec![0, 262_144]);
    assert_eq!(blocks_for_range(100, 600_000), vec![0, 262_144, 524_288]);
    assert_eq!(blocks_for_range(9, 3), [] as [u64; 0]);
}

#[tokio::test]
async fn live_block_cache_round_trips_and_misses() {
    let store = bakawatch_store::test_helpers::live_store().await;
    let id = format!("blk-{}", std::process::id());
    assert_eq!(store.media.block_get(&id, 0).await.unwrap(), None);
    store.media.block_put(&id, 0, &[1, 2, 3]).await.unwrap();
    assert_eq!(
        store.media.block_get(&id, 0).await.unwrap(),
        Some(vec![1, 2, 3])
    );
    assert_eq!(store.media.block_get(&id, 262_144).await.unwrap(), None);
}
