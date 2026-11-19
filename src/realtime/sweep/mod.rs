//! Temporary-room sweeper (SYNC-160).
//!
//! Random-slug rooms are temporary: once their `empty_since_ms` is at least
//! [`TEMP_ROOM_EMPTY_TTL_MS`] (24 h) old, one sweep pass deletes them through
//! [`remove_room_data`](super::delete::remove_room_data) — the same key
//! families and index sets as explicit deletion, without the ownership check
//! (there is no caller to authorize; permanence is the guard). The pass
//! lists candidates from `room:index` (`SMEMBERS`, never SCAN) and never
//! deletes a permanent room (see [`is_permanent`](super::state::is_permanent)),
//! a room with participants, a room whose socket set is still live
//! (injected per pass, so tests need no sockets), or a room whose empty age
//! is unknown (`None`, e.g. pre-SYNC-160 records).
//!
//! [`sweep_once`] is the pure-clock pass (the clock is a parameter, so tests
//! move time without sleeps); [`spawn_sweep_task_with_shutdown`] runs it on
//! a timer in the server process. Passes are idempotent: a second run over
//! the same store deletes nothing new. Only counts are logged (no slugs at
//! info level); per-room deletions log at debug with the standard redaction.

use std::collections::HashSet;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use super::delete::remove_room_data;
use super::delete_store::DeleteStore;
use super::state::{RoomState, is_permanent, now_ms};
use crate::store::keys;

/// Empty age after which a temporary room is swept: 24 h.
pub const TEMP_ROOM_EMPTY_TTL_MS: i64 = 24 * 60 * 60 * 1000;
/// Default sweep interval: every 10 minutes (overridable via
/// `TEMP_ROOM_SWEEP_INTERVAL_SECS`).
pub const DEFAULT_SWEEP_INTERVAL_SECS: u64 = 600;

/// Outcome of one [`sweep_once`] pass.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SweepOutcome {
    /// Room ids read from `room:index` (including skipped and gone ones).
    pub checked: usize,
    /// Temporary rooms deleted by this pass.
    pub deleted: usize,
}

/// Whether `state` is eligible for sweeping at `now_ms`: temporary, no
/// participants, and empty for at least [`TEMP_ROOM_EMPTY_TTL_MS`]. Pure and
/// unit-testable; [`sweep_once`] adds the store liveness check on top.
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

/// One sweep pass over `store` at `now_ms`: delete every sweepable room from
/// `room:index` whose id is not in `is_live`. Returns the counts; store
/// failures abort the pass with the backend error (the next timer tick
/// retries). Idempotent: re-running over the same store deletes nothing new.
pub async fn sweep_once<S: DeleteStore>(
    store: &S,
    now_ms: i64,
    is_live: &(dyn Fn(&str) -> bool + Send + Sync),
) -> Result<SweepOutcome, S::Error> {
    let mut outcome = SweepOutcome::default();
    let ids = store.smembers(keys::room_index()).await?;
    outcome.checked = ids.len();
    for room_id in &ids {
        let Some(state) = store.load_state(room_id).await? else {
            continue;
        };
        if sweepable(&state, now_ms) && !is_live(room_id) {
            remove_room_data(store, room_id, &state).await?;
            outcome.deleted += 1;
            tracing::debug!(
                room = %crate::telemetry::redact("roomId", room_id),
                "temporary room swept"
            );
        }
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
pub fn spawn_sweep_task_with_shutdown<S, L, Fut>(
    store: S,
    interval: Duration,
    mut shutdown: tokio::sync::watch::Receiver<bool>,
    live_rooms: L,
) -> tokio::task::JoinHandle<()>
where
    S: DeleteStore + Send + Sync + 'static,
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
            match sweep_once(&store, now_ms(), &|room| live.contains(room)).await {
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
