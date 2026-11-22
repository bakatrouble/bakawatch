//! 256 KiB block cache for the local-file range route (L01, PLAN §4).
//!
//! Blocks live at `media:local:block:{id}:{start}` with a 1 h TTL; the set
//! `media:local:blocks:{id}` tracks which starts exist (room deletion scans
//! both families). Binary bytes travel base64-encoded so the cache only needs
//! the string [`Store`](bakasync_store::valkey::Store) API — no new store methods.

use base64::Engine as _;

use bakasync_store::valkey::{Store, keys};

/// Block size (PLAN §2.6: 256 KiB).
pub const BLOCK_BYTES: u64 = 262_144;

/// Backend errors for [`BlockCache`].
#[derive(Debug, thiserror::Error)]
pub enum BlockError {
    /// The store is unreachable or misbehaving.
    #[error("block cache unavailable: {0}")]
    Unavailable(String),
}

impl From<bakasync_store::valkey::StoreError> for BlockError {
    fn from(err: bakasync_store::valkey::StoreError) -> Self {
        Self::Unavailable(err.to_string())
    }
}

/// Block-cache backend (PLAN §4 `media:local:block:*` keys).
pub trait BlockCache: Clone + Send + Sync {
    /// Load one block, or `Ok(None)` when absent or corrupt.
    fn block_get(
        &self,
        media_id: &str,
        start: u64,
    ) -> impl Future<Output = Result<Option<Vec<u8>>, BlockError>> + Send;
    /// Store one block with the 1 h TTL and track its start in
    /// `media:local:blocks:{id}`.
    fn block_put(
        &self,
        media_id: &str,
        start: u64,
        bytes: &[u8],
    ) -> impl Future<Output = Result<(), BlockError>> + Send;
}

impl BlockCache for Store {
    async fn block_get(&self, media_id: &str, start: u64) -> Result<Option<Vec<u8>>, BlockError> {
        Ok(self
            .get(&keys::local_media_block(media_id, start))
            .await?
            .and_then(|encoded| {
                base64::engine::general_purpose::STANDARD
                    .decode(encoded)
                    .ok()
            }))
    }

    async fn block_put(&self, media_id: &str, start: u64, bytes: &[u8]) -> Result<(), BlockError> {
        let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
        self.set_with_ttl(
            &keys::local_media_block(media_id, start),
            &encoded,
            bakasync_store::valkey::LOCAL_BLOCK_TTL_SECS,
        )
        .await?;
        self.block_index_add(media_id, start).await?;
        Ok(())
    }
}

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

/// In-memory [`BlockCache`] for tests: no TTL, plus hit/miss counters so
/// tests prove a cache hit avoids a provider read. Behind `test-helpers`
/// (SYNC-223) so release builds never contain it.
#[cfg(any(test, feature = "test-helpers"))]
#[derive(Clone, Debug, Default)]
pub struct MemoryBlockCache {
    inner: std::sync::Arc<std::sync::Mutex<MemoryBlocks>>,
}

#[cfg(any(test, feature = "test-helpers"))]
#[derive(Debug, Default)]
struct MemoryBlocks {
    blocks: std::collections::HashMap<(String, u64), Vec<u8>>,
    index: std::collections::HashSet<(String, u64)>,
    hits: u64,
    misses: u64,
}

#[cfg(any(test, feature = "test-helpers"))]
impl MemoryBlockCache {
    /// Cache hits so far.
    #[must_use]
    pub fn hits(&self) -> u64 {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .hits
    }

    /// Cache misses so far.
    #[must_use]
    pub fn misses(&self) -> u64 {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .misses
    }

    /// Tracked starts for a media id (the `blocks:{id}` set equivalent).
    #[must_use]
    pub fn indexed(&self, media_id: &str) -> Vec<u64> {
        let inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut starts: Vec<u64> = inner
            .index
            .iter()
            .filter(|(id, _)| id == media_id)
            .map(|(_, start)| *start)
            .collect();
        starts.sort_unstable();
        starts
    }
}

#[cfg(any(test, feature = "test-helpers"))]
#[allow(clippy::unused_async_trait_impl)] // in-memory fake of an async cache trait; nothing to await.
impl BlockCache for MemoryBlockCache {
    async fn block_get(&self, media_id: &str, start: u64) -> Result<Option<Vec<u8>>, BlockError> {
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let hit = inner.blocks.get(&(media_id.to_owned(), start)).cloned();
        if hit.is_some() {
            inner.hits += 1;
        } else {
            inner.misses += 1;
        }
        Ok(hit)
    }

    async fn block_put(&self, media_id: &str, start: u64, bytes: &[u8]) -> Result<(), BlockError> {
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        inner
            .blocks
            .insert((media_id.to_owned(), start), bytes.to_vec());
        inner.index.insert((media_id.to_owned(), start));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    async fn memory_cache_tracks_hits_and_index() {
        let cache = MemoryBlockCache::default();
        assert_eq!(cache.block_get("m1", 0).await.unwrap(), None);
        assert_eq!(cache.misses(), 1);
        cache.block_put("m1", 0, &[1, 2, 3]).await.unwrap();
        cache.block_put("m1", 262_144, &[4]).await.unwrap();
        assert_eq!(cache.block_get("m1", 0).await.unwrap(), Some(vec![1, 2, 3]));
        assert_eq!(cache.hits(), 1);
        assert_eq!(cache.indexed("m1"), vec![0, 262_144]);
        assert_eq!(cache.indexed("m2"), [] as [u64; 0]);
    }
}
