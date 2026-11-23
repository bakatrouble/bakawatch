//! 256 KiB block cache for the local-file range route (L01).
//!
//! Blocks live at `media:local:block:{id}:{start}` with a 1 h TTL; the set
//! `media:local:blocks:{id}` tracks which starts exist (room deletion scans
//! both families). Binary bytes travel base64-encoded so the cache only needs
//! the string [`Store`](bakawatch_store::valkey::Store) API — no new store methods.

/// Block size (256 KiB).
pub const BLOCK_BYTES: u64 = 262_144;

/// Aligned start of the block containing `offset`.
#[must_use]
pub fn block_start_for(offset: u64) -> u64 {
    offset / BLOCK_BYTES * BLOCK_BYTES
}

/// Aligned starts of every block covering the inclusive range
/// `[start, end]`. Returns an empty vec when `start > end`.
#[must_use]
pub fn blocks_for_range(start: u64, end: u64) -> Vec<u64> {
    if start > end {
        return Vec::new();
    }
    let mut starts = Vec::new();
    let mut at = block_start_for(start);
    while at <= end {
        starts.push(at);
        at = at.saturating_add(BLOCK_BYTES);
        if at < BLOCK_BYTES {
            break;
        }
    }
    starts
}

#[cfg(test)]
mod tests {
    use super::*;
    use bakawatch_store::media::seams::BlockCache;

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
}
