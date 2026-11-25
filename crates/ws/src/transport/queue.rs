//! Per-socket outbound queue cap and `requestId` dedupe set.
//!
//! The outbound mpsc channel is created with [`OUTBOUND_QUEUE_CAP`] slots and
//! every producer uses `try_send`: when the queue is full the socket is
//! dropped with a close frame instead of blocking (see `transport`).

use std::collections::{HashSet, VecDeque};

/// Maximum queued but unsent outbound messages per socket (64).
/// The 65th `try_send` fails and the socket is dropped with close code 1013.
pub const OUTBOUND_QUEUE_CAP: usize = 64;

/// Maximum remembered `requestId`s per socket.
pub const RECENT_REQUEST_IDS_CAP: usize = 256;

/// Bounded per-socket set of recently seen `requestId`s.
///
/// `insert` returns `true` for a fresh id and `false` for a duplicate.
/// When full, the oldest id is evicted, so memory stays bounded.
#[derive(Debug)]
pub struct RequestIdDedupe {
    seen: HashSet<String>,
    order: VecDeque<String>,
    cap: usize,
}

impl RequestIdDedupe {
    /// Empty set holding up to `cap` ids.
    #[must_use]
    pub fn new(cap: usize) -> Self {
        Self {
            seen: HashSet::new(),
            order: VecDeque::new(),
            cap: cap.max(1),
        }
    }

    /// Record `id`. Returns `true` when first seen, `false` on duplicates.
    pub fn insert(&mut self, id: String) -> bool {
        if self.seen.contains(&id) {
            return false;
        }
        if self.order.len() >= self.cap
            && let Some(oldest) = self.order.pop_front()
        {
            self.seen.remove(&oldest);
        }
        self.order.push_back(id.clone());
        self.seen.insert(id);
        true
    }

    /// Number of ids currently remembered.
    #[must_use]
    pub fn len(&self) -> usize {
        self.seen.len()
    }

    /// Whether the set holds no ids.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.seen.is_empty()
    }
}

impl Default for RequestIdDedupe {
    fn default() -> Self {
        Self::new(RECENT_REQUEST_IDS_CAP)
    }
}
