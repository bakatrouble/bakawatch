//! Bounded LRU cache of rewritten HLS playlists (T21, PLAN §4).
//!
//! Keyed by playlist URL hash (see
//! [`url_sha256_hex`](super::token::url_sha256_hex)); old
//! `hls-rewrite-cache.ts` parity (`MAX_ENTRIES`, 15 s TTL). Expiry is lazy
//! on read so no background task is needed; touched entries move to the
//! back, and the front (oldest) is evicted when full.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

/// Maximum cached playlists (old `MAX_ENTRIES` parity).
pub const HLS_REWRITE_CACHE_MAX_ENTRIES: usize = 256;

/// Rewrite-cache TTL (old `HLS_REWRITE_CACHE_TTL_MS` parity).
pub const HLS_REWRITE_CACHE_TTL_SECS: u64 = 15;

/// Bounded LRU of rewritten playlists, keyed by playlist URL hash.
#[derive(Debug, Default)]
pub struct HlsCache {
    entries: HashMap<String, HlsCacheEntry>,
    order: VecDeque<String>,
}

#[derive(Debug, Clone)]
pub struct HlsCacheEntry {
    /// Rewritten playlist body.
    pub body: Vec<u8>,
    /// Content type for the rewritten body.
    pub content_type: String,
    expires_at: Instant,
}

impl HlsCache {
    /// Cached body when present and fresh; expired entries are dropped.
    pub fn get(&mut self, key: &str, now: Instant) -> Option<HlsCacheEntry> {
        let entry = self.entries.get(key)?.clone();
        if entry.expires_at <= now {
            self.entries.remove(key);
            self.order.retain(|old| old != key);
            return None;
        }
        self.touch(key);
        Some(entry)
    }

    /// Insert or replace an entry, evicting oldest-first past capacity.
    pub fn put(
        &mut self,
        key: String,
        body: Vec<u8>,
        content_type: String,
        now: Instant,
        ttl: Duration,
    ) {
        if self.entries.contains_key(&key) {
            self.touch(&key);
        } else {
            while self.entries.len() >= HLS_REWRITE_CACHE_MAX_ENTRIES {
                let Some(oldest) = self.order.pop_front() else {
                    break;
                };
                self.entries.remove(&oldest);
            }
            self.order.push_back(key.clone());
        }
        self.entries.insert(
            key,
            HlsCacheEntry {
                body,
                content_type,
                expires_at: now + ttl,
            },
        );
    }

    fn touch(&mut self, key: &str) {
        self.order.retain(|old| old != key);
        self.order.push_back(key.to_owned());
    }
}
