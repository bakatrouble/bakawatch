//! Per-socket outbound queue cap and `requestId` dedupe set.
//!
//! The outbound mpsc channel is created with [`OUTBOUND_QUEUE_CAP`] slots and
//! every producer uses `try_send`: when the queue is full the socket is
//! dropped with a close frame instead of blocking (see `transport`).

use std::collections::{HashSet, VecDeque};

/// Maximum queued but unsent outbound messages per socket (PLAN §2.2: 64).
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

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::mpsc;

    #[test]
    fn outbound_cap_is_64() {
        assert_eq!(OUTBOUND_QUEUE_CAP, 64);
    }

    #[test]
    fn queue_rejects_65th_message_without_blocking() {
        let (tx, _rx) = mpsc::channel::<String>(OUTBOUND_QUEUE_CAP);
        for i in 0..OUTBOUND_QUEUE_CAP {
            tx.try_send(i.to_string()).expect("slot available");
        }
        assert!(tx.try_send("overflow".to_string()).is_err());
    }

    #[test]
    fn duplicate_request_id_is_rejected() {
        let mut dedupe = RequestIdDedupe::default();
        assert!(dedupe.insert("abc".to_string()));
        assert!(!dedupe.insert("abc".to_string()));
        assert!(dedupe.insert("def".to_string()));
        assert_eq!(dedupe.len(), 2);
    }

    #[test]
    fn dedupe_set_stays_bounded() {
        let mut dedupe = RequestIdDedupe::new(4);
        for i in 0..10 {
            dedupe.insert(i.to_string());
        }
        assert!(dedupe.len() <= 4);
    }
}
