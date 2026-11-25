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
