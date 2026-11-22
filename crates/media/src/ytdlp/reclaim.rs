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
use std::future::Future;
use std::time::Duration;

use super::lease::LeaseBackend;
use bakasync_store::valkey::keys;

pub use bakasync_domain::leases::{
    RESOLVE_ABANDONED, ReclaimDecision, ReclaimOutcome, reclaim_interval_ms,
};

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
/// passes as well as mid-sleep. The monolith passes its WS shutdown watcher.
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
                () = tokio::time::sleep(interval) => {}
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reclaim_interval_table() {
        // Port of `derivedResolveReclaimIntervalMs`: max(5 s, ttl * 500 ms).
        assert_eq!(reclaim_interval_ms(30_000), 10_000);
        assert_eq!(reclaim_interval_ms(10_000), 5_000);
        assert_eq!(reclaim_interval_ms(1_000), 5_000);
        assert_eq!(RESOLVE_ABANDONED, "resolve_abandoned");
    }
}
