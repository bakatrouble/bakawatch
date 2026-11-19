//! Reclaim pass for abandoned resolve leases (N02, PLAN §4).
//!
//! Members of `media:ytdlp:pending-resolves` whose lease key is gone lost
//! their holder (crash, no heartbeat past the TTL). The pass drops
//! malformed members, skips live leases, and hands each abandoned
//! `(room, item)` to a handler that re-queues it or marks the item error
//! with reason [`RESOLVE_ABANDONED`]. Either way the member leaves the SET.
//! [`spawn_reclaim_task`] runs the pass on a [`tokio`] interval: the single
//! spawn site for the scheduler (wired from `main.rs` once a resolve
//! handler exists).

#[cfg(test)]
#[allow(dead_code)]
#[allow(clippy::duplicate_mod)]
#[path = "../../../tests/support/kevy_store.rs"]
mod kevy_store;
use std::future::Future;
use std::time::Duration;

use super::lease::LeaseBackend;
use super::lock::lock_heartbeat_ttl_secs;
use crate::storage::valkey::keys;

/// Item error reason recorded when a resolve is abandoned.
pub const RESOLVE_ABANDONED: &str = "resolve_abandoned";

/// Port of `derivedResolveReclaimIntervalMs` (old `policy.ts`):
/// `max(5 s, lock_ttl * 500 ms)`.
#[must_use]
pub fn reclaim_interval_ms(timeout_ms: u64) -> u64 {
    lock_heartbeat_ttl_secs(timeout_ms)
        .saturating_mul(500)
        .max(5_000)
}

/// What the caller did with an abandoned `(room, item)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReclaimDecision {
    /// The resolve was queued again; the new holder takes a fresh lease.
    Requeued,
    /// The item was marked error with reason [`RESOLVE_ABANDONED`].
    MarkedError,
    /// The item no longer needs a resolve (room/item gone, or not
    /// `resolving`): no re-run, no write, the member just leaves the SET.
    Dropped,
}

/// Counts from one [`reclaim_abandoned_resolves`] pass.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ReclaimOutcome {
    /// SET members scanned.
    pub scanned: usize,
    /// Members whose lease key is gone.
    pub abandoned: usize,
    /// Abandoned members the handler re-queued.
    pub requeued: usize,
    /// Abandoned members the handler marked error.
    pub marked_error: usize,
    /// Abandoned members the handler dropped (no longer resolving).
    pub dropped: usize,
    /// Malformed members dropped from the SET.
    pub dropped_malformed: usize,
}

/// Scan the reclaim SET: drop malformed members, skip live leases, and
/// resolve each abandoned `(room, item)` through `on_abandoned`.
/// Every handled member leaves the SET.
pub async fn reclaim_abandoned_resolves<B, H, Fut>(
    backend: &B,
    mut on_abandoned: H,
) -> Result<ReclaimOutcome, B::Error>
where
    B: LeaseBackend,
    H: FnMut(String, String) -> Fut,
    Fut: Future<Output = ReclaimDecision> + Send,
{
    let mut outcome = ReclaimOutcome::default();
    for member in backend.pending_members().await? {
        outcome.scanned += 1;
        let Some((room_id, item_id)) = super::lease::parse_pending_member(&member) else {
            backend.untrack_pending(&member).await?;
            outcome.dropped_malformed += 1;
            continue;
        };
        if backend
            .lease_owner(&keys::ytdlp_resolve_lease(&room_id, &item_id))
            .await?
            .is_some()
        {
            continue; // Holder alive; heartbeat owns it.
        }
        outcome.abandoned += 1;
        match on_abandoned(room_id, item_id).await {
            ReclaimDecision::Requeued => outcome.requeued += 1,
            ReclaimDecision::MarkedError => outcome.marked_error += 1,
            ReclaimDecision::Dropped => outcome.dropped += 1,
        }
        backend.untrack_pending(&member).await?;
    }
    Ok(outcome)
}

/// Run [`reclaim_abandoned_resolves`] now and then every `interval`.
/// Returns the task handle; dropping it does not stop the loop, so keep
/// the handle (or abort it) for the process lifetime.
pub fn spawn_reclaim_task<B, H, Fut>(
    backend: B,
    interval: Duration,
    mut on_abandoned: H,
) -> tokio::task::JoinHandle<()>
where
    B: LeaseBackend + Send + Sync + 'static,
    H: FnMut(String, String) -> Fut + Send + 'static,
    Fut: Future<Output = ReclaimDecision> + Send + 'static,
{
    tokio::spawn(async move {
        loop {
            match reclaim_abandoned_resolves(&backend, &mut on_abandoned).await {
                Ok(outcome) if outcome.abandoned > 0 => {
                    tracing::info!(
                        scanned = outcome.scanned,
                        abandoned = outcome.abandoned,
                        "yt-dlp reclaimed abandoned resolves"
                    );
                }
                Err(_) => {
                    tracing::warn!("yt-dlp reclaim pass failed");
                }
                _ => {}
            }
            tokio::time::sleep(interval).await;
        }
    })
}

/// [`spawn_reclaim_task`] that stops on the server shutdown signal: the
/// loop breaks as soon as `shutdown` fires (or is already fired), between
/// passes as well as mid-sleep. `main.rs` passes
/// [`WsState::shutdown_watcher`](crate::ws::WsState::shutdown_watcher).
pub fn spawn_reclaim_task_with_shutdown<B, H, Fut>(
    backend: B,
    interval: Duration,
    mut shutdown: tokio::sync::watch::Receiver<bool>,
    mut on_abandoned: H,
) -> tokio::task::JoinHandle<()>
where
    B: LeaseBackend + Send + Sync + 'static,
    H: FnMut(String, String) -> Fut + Send + 'static,
    Fut: Future<Output = ReclaimDecision> + Send + 'static,
{
    tokio::spawn(async move {
        loop {
            if *shutdown.borrow() {
                break;
            }
            match reclaim_abandoned_resolves(&backend, &mut on_abandoned).await {
                Ok(outcome) if outcome.abandoned > 0 => {
                    tracing::info!(
                        scanned = outcome.scanned,
                        abandoned = outcome.abandoned,
                        "yt-dlp reclaimed abandoned resolves"
                    );
                }
                Err(_) => {
                    tracing::warn!("yt-dlp reclaim pass failed");
                }
                _ => {}
            }
            tokio::select! {
                _ = shutdown.changed() => break,
                _ = tokio::time::sleep(interval) => {}
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    use super::kevy_store::KevyStore;
    #[test]
    fn reclaim_interval_table() {
        // Port of `derivedResolveReclaimIntervalMs`: max(5 s, ttl * 500 ms).
        assert_eq!(reclaim_interval_ms(30_000), 10_000);
        assert_eq!(reclaim_interval_ms(10_000), 5_000);
        assert_eq!(reclaim_interval_ms(1_000), 5_000);
        assert_eq!(RESOLVE_ABANDONED, "resolve_abandoned");
    }

    #[tokio::test]
    async fn reclaim_marks_abandoned_and_drops_malformed() {
        let backend = KevyStore::default();
        // Live lease: skipped. Missing lease: abandoned. Junk: dropped.
        backend.set_ex(&keys::ytdlp_resolve_lease("r1", "i1"), "holder", 30);
        let pending = keys::ytdlp_pending_resolves();
        for member in ["r1\ti1", "r1\ti2", "junk-no-tab"] {
            backend.sadd(pending, member);
        }
        let seen: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
        let seen_in = seen.clone();
        let outcome = reclaim_abandoned_resolves(&backend, move |room, item| {
            let seen = seen_in.clone();
            async move {
                seen.lock().expect("seen").push((room, item));
                ReclaimDecision::MarkedError
            }
        })
        .await
        .expect("reclaim");
        assert_eq!(
            outcome,
            ReclaimOutcome {
                scanned: 3,
                abandoned: 1,
                requeued: 0,
                marked_error: 1,
                dropped_malformed: 1,
                dropped: 0,
            }
        );
        assert_eq!(
            *seen.lock().expect("seen"),
            [("r1".to_owned(), "i2".to_owned())]
        );
        // Only the live member remains tracked.
        assert_eq!(backend.set_members(pending), ["r1\ti1".to_owned()]);
    }

    #[tokio::test]
    async fn reclaim_task_ticks_on_its_interval() {
        use std::sync::atomic::{AtomicU64, Ordering};
        let backend = KevyStore::default();
        backend.sadd(keys::ytdlp_pending_resolves(), "r9\ti9");
        let ticks = Arc::new(AtomicU64::new(0));
        let ticks_in = ticks.clone();
        let handle = spawn_reclaim_task(backend, Duration::from_millis(10), move |_, _| {
            let ticks = ticks_in.clone();
            async move {
                ticks.fetch_add(1, Ordering::SeqCst);
                ReclaimDecision::Requeued
            }
        });
        tokio::time::sleep(Duration::from_millis(50)).await;
        handle.abort();
        assert!(
            ticks.load(Ordering::SeqCst) >= 1,
            "the interval task must tick"
        );
    }

    #[tokio::test]
    async fn reclaim_task_with_shutdown_stops_on_signal() {
        use std::sync::atomic::{AtomicU64, Ordering};
        let backend = KevyStore::default();
        backend.sadd(keys::ytdlp_pending_resolves(), "r9\ti9");
        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let ticks = Arc::new(AtomicU64::new(0));
        let ticks_in = ticks.clone();
        let handle = spawn_reclaim_task_with_shutdown(
            backend,
            Duration::from_millis(10),
            shutdown_rx,
            move |_, _| {
                let ticks = ticks_in.clone();
                async move {
                    ticks.fetch_add(1, Ordering::SeqCst);
                    ReclaimDecision::Requeued
                }
            },
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(
            ticks.load(Ordering::SeqCst) >= 1,
            "the task must tick before shutdown"
        );
        shutdown_tx.send(true).expect("shutdown sends");
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("the task must stop on shutdown")
            .expect("task joins");
    }
}
