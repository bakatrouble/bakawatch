//! Temporary-room sweeper (SYNC-160, SQL index in SYNC-164).
//!
//! Random-slug rooms are temporary: once empty for at least
//! [`TEMP_ROOM_EMPTY_TTL_MS`] (24 h) they are deleted. Candidates come from
//! the SQL registry ([`RoomRegistry::sweep_candidates`] with a cutoff of
//! `now - TTL`); permanence is the guard. Before deleting, each candidate is
//! rechecked against live Valkey state (canonical): the room must still have
//! no participants and its live `empty_since_ms` must still be old. A room
//! that gained a user since its registry write is kept (mechanism (b): the
//! registry is an index, Valkey decides). Stale registry rows whose Valkey
//! state is gone are removed from the registry without counting as
//! deletions. Socket liveness (`is_live`, injected per pass) also keeps a
//! room. Passes are idempotent; only counts log at info (no slugs).
//!
//! [`sweep_once`] is the pure-clock pass (injectable `now_ms`, no sleeps);
//! [`spawn_sweep_task_with_shutdown`] runs it on a timer. [`sweepable`]
//! judges one live state and stays unit-testable.

use std::collections::HashSet;
use std::fmt::Debug;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use super::delete::remove_room_data;
use super::delete_store::DeleteStore;
use super::state::{RoomState, is_permanent, now_ms};
use crate::storage::RoomRegistry;

/// Empty age after which a temporary room is swept: 24 h.
pub const TEMP_ROOM_EMPTY_TTL_MS: i64 = 24 * 60 * 60 * 1000;
/// Default sweep interval: every 10 minutes (overridable via
/// `TEMP_ROOM_SWEEP_INTERVAL_SECS`).
pub const DEFAULT_SWEEP_INTERVAL_SECS: u64 = 600;

/// Outcome of one [`sweep_once`] pass.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SweepOutcome {
    /// Registry candidates read (including skipped and stale ones).
    pub checked: usize,
    /// Temporary rooms deleted by this pass.
    pub deleted: usize,
}

/// Why [`sweep_once`] aborted: the registry or the live store failed. The
/// next timer tick retries.
#[derive(Debug)]
pub enum SweepError<R, S> {
    /// The registry candidate list or cleanup failed.
    Registry(R),
    /// The live Valkey read or data removal failed.
    Store(S),
}

/// Whether `state` is eligible for sweeping at `now_ms`: temporary, no
/// participants, and empty for at least [`TEMP_ROOM_EMPTY_TTL_MS`]. Pure and
/// unit-testable; [`sweep_once`] applies it to live Valkey state.
#[must_use]
pub fn sweepable(state: &RoomState, now_ms: i64) -> bool {
    if is_permanent(state) {
        return false;
    }
    if !state.participants.is_empty() {
        return false;
    }
    match state.empty_since_ms {
        Some(since) => now_ms.saturating_sub(since) >= TEMP_ROOM_EMPTY_TTL_MS,
        // Unknown empty age (pre-SYNC-160 record): keep.
        None => false,
    }
}

/// One sweep pass at `now_ms`: read candidates from `registry`, recheck each
/// against live Valkey `store`, and delete through [`remove_room_data`]
/// plus the registry row. Rooms still live on sockets (`is_live`), rooms
/// whose live state is gone (stale registry rows are cleaned), and rooms
/// the live recheck keeps are skipped. Idempotent: re-running over the same
/// registry deletes nothing new.
pub async fn sweep_once<R: RoomRegistry, S: DeleteStore>(
    registry: &R,
    store: &S,
    now_ms: i64,
    is_live: &(dyn Fn(&str) -> bool + Send + Sync),
) -> Result<SweepOutcome, SweepError<R::Error, S::Error>> {
    let cutoff = now_ms.saturating_sub(TEMP_ROOM_EMPTY_TTL_MS);
    let candidates = registry
        .sweep_candidates(cutoff)
        .await
        .map_err(SweepError::Registry)?;
    let mut outcome = SweepOutcome {
        checked: candidates.len(),
        deleted: 0,
    };
    for candidate in &candidates {
        let room_id = candidate.id.as_str();
        let slug = if candidate.slug.is_empty() {
            room_id
        } else {
            candidate.slug.as_str()
        };
        // Registry-side permanence short-circuits the Valkey read; the live
        // recheck below judges permanence again.
        if is_permanent(candidate) {
            continue;
        }
        if is_live(slug) {
            continue;
        }
        let Some(live) = store.load_state(room_id).await.map_err(SweepError::Store)? else {
            // Valkey state is gone (deleted without registry cleanup):
            // drop the stale row so later passes stop seeing it.
            registry
                .remove_room(room_id)
                .await
                .map_err(SweepError::Registry)?;
            continue;
        };
        if !sweepable(&live, now_ms) {
            continue;
        }
        remove_room_data(store, room_id, &live)
            .await
            .map_err(SweepError::Store)?;
        registry
            .remove_room(room_id)
            .await
            .map_err(SweepError::Registry)?;
        outcome.deleted += 1;
        tracing::debug!(
            room = %crate::telemetry::redact("roomId", slug),
            "temporary room swept"
        );
    }
    // Counts only at info: no room names or slugs (see module docs).
    if outcome.deleted > 0 {
        tracing::info!(
            checked = outcome.checked,
            deleted = outcome.deleted,
            "temporary room sweep deleted rooms"
        );
    } else {
        tracing::debug!(
            checked = outcome.checked,
            "temporary room sweep: nothing to delete"
        );
    }
    Ok(outcome)
}

/// Run [`sweep_once`] now and then every `interval` until `shutdown` fires.
/// `live_rooms` snapshots the rooms with connected sockets before each pass
/// (the registry lives in the WS state; the sweep module stays store-only).
/// Store failures warn and retry on the next tick.
pub fn spawn_sweep_task_with_shutdown<R, S, L, Fut>(
    registry: R,
    store: S,
    interval: Duration,
    mut shutdown: tokio::sync::watch::Receiver<bool>,
    live_rooms: L,
) -> tokio::task::JoinHandle<()>
where
    R: RoomRegistry + Send + Sync + 'static,
    S: DeleteStore + Send + Sync + 'static,
    R::Error: Debug,
    S::Error: Debug,
    L: Fn() -> Fut + Send + Sync + 'static,
    Fut: Future<Output = HashSet<String>> + Send,
{
    let live_rooms = Arc::new(live_rooms);
    tokio::spawn(async move {
        loop {
            if *shutdown.borrow() {
                break;
            }
            let live = live_rooms().await;
            match sweep_once(&registry, &store, now_ms(), &|room| live.contains(room)).await {
                Ok(_) => {}
                Err(err) => tracing::warn!("temporary room sweep pass failed: {err:?}"),
            }
            tokio::select! {
                _ = shutdown.changed() => break,
                _ = tokio::time::sleep(interval) => {}
            }
        }
    })
}

#[cfg(test)]
#[allow(dead_code)]
#[allow(clippy::duplicate_mod)]
#[path = "../../../tests/support/kevy_store.rs"]
mod kevy_store;

#[cfg(test)]
mod tests;
