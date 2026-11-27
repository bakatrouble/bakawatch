//! Temporary-room sweeper.
//!
//! Random-slug rooms are temporary: once empty for at least
//! [`TEMP_ROOM_EMPTY_TTL_MS`] (24 h) they are deleted. Candidates come from
//! the SQL registry ([`RoomsRepo::sweep_candidates`] with a cutoff of
//! `now - TTL`); permanence is the guard. Before deleting, each candidate is
//! rechecked against live Valkey state (canonical): the room must still have
//! no connected participants and its live `empty_since` must still be past the
//! cutoff. A room
//! that gained a user since its registry write is kept (mechanism (b): the
//! registry is an index, Valkey decides). Stale registry rows whose Valkey
//! state is gone are removed from the registry without counting as
//! deletions. Socket liveness (`is_live`, injected per pass) also keeps a
//! room. Passes are idempotent; only counts log at info (no slugs).
//!
//! [`sweep_once`] is the pure-clock pass (injectable `now_ms`, no sleeps);
//! [`spawn_sweep_task_with_shutdown`] runs it on a timer. [`sweepable`]
//! judges one live state and stays unit-testable.

use bakawatch_schema::instant::from_unix_millis;
use std::collections::HashSet;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use crate::room::lifecycle::delete::{DeleteError, remove_room_data};
use crate::room::lifecycle::leftovers::prune_leftovers;
use bakawatch_schema::room::RoomState;
use bakawatch_schema::room::rules::presence::UNHEARTBEATED_GRACE_MS;
use bakawatch_schema::room::rules::state::now_ms;
use bakawatch_store::Store;
use bakawatch_store::repos::rooms::is_permanent;
use bakawatch_store::sql::SqlStoreError;

/// Empty age after which a temporary room is swept: 24 h.
pub const TEMP_ROOM_EMPTY_TTL_MS: i64 = 24 * 60 * 60 * 1000;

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
pub enum SweepError {
    /// The registry candidate list or cleanup failed.
    Registry(SqlStoreError),
    /// The live Valkey read or data removal failed.
    Store(DeleteError),
}

/// Whether `state` is eligible for sweeping at `now_ms`: temporary, no
/// connected participants, and empty for at least [`TEMP_ROOM_EMPTY_TTL_MS`]. Pure and
/// unit-testable; [`sweep_once`] applies it to live Valkey state.
#[must_use]
pub fn sweepable(state: &RoomState, now_ms: i64) -> bool {
    if is_permanent(state) {
        return false;
    }
    if state.has_connected_participants() {
        return false;
    }
    match state.empty_since {
        Some(since) => {
            from_unix_millis(now_ms) - since >= time::Duration::milliseconds(TEMP_ROOM_EMPTY_TTL_MS)
        }
        // Unknown empty age (record without the field): keep.
        None => false,
    }
}

/// Read the canonical live state for `room_id`, mapping a Valkey failure to
/// [`SweepError::Store`].
async fn load_live_state(store: &Store, room_id: &str) -> Result<Option<RoomState>, SweepError> {
    store
        .live
        .get_state(room_id)
        .await
        .map_err(|err| SweepError::Store(DeleteError::Store(format!("{err:?}"))))
}

/// Drop a stale registry row whose Valkey state is gone so later passes stop
/// seeing it; counts as kept. `true` is never returned.
async fn drop_stale_row(store: &Store, room_id: &str) -> Result<bool, SweepError> {
    store
        .rooms
        .remove_room(room_id)
        .await
        .map_err(SweepError::Registry)?;
    Ok(false)
}

/// Delete `live` when it is [`sweepable`], else keep it; `true` means deleted.
async fn delete_if_sweepable(
    store: &Store,
    room_id: &str,
    live: &RoomState,
    now_ms: i64,
) -> Result<bool, SweepError> {
    if !sweepable(live, now_ms) {
        return Ok(false);
    }
    remove_room_data(store, room_id, live)
        .await
        .map_err(SweepError::Store)?;
    store
        .rooms
        .remove_room(room_id)
        .await
        .map_err(SweepError::Registry)?;
    tracing::debug!(
        room = %bakawatch_telemetry::redact::redact("roomId", room_id),
        "temporary room swept"
    );
    Ok(true)
}

/// Judge and act on one registry candidate: `true` when the room was deleted,
/// `false` when it is kept. A stale registry row (no live state) is removed
/// from the registry and counts as kept.
async fn sweep_candidate(
    store: &Store,
    candidate: &RoomState,
    now_ms: i64,
    is_live: &(dyn Fn(&str) -> bool + Send + Sync),
) -> Result<bool, SweepError> {
    let room_id = candidate.room_id.as_str();
    // Registry-side permanence short-circuits the Valkey read; the live
    // recheck judges permanence again (migration rule included).
    if is_permanent(candidate) || is_live(room_id) {
        return Ok(false);
    }
    match load_live_state(store, room_id).await? {
        Some(live) => {
            let live = clear_leftovers(store, room_id, live, now_ms).await?;
            delete_if_sweepable(store, room_id, &live, now_ms).await
        }
        None => drop_stale_row(store, room_id).await,
    }
}

/// Remove the room's leftover participants (no heartbeat, joined past the
/// grace). The room has no sockets here, so every such row is a leftover.
/// Returns the state after the removal, or `live` unchanged when none went.
async fn clear_leftovers(
    store: &Store,
    room_id: &str,
    live: RoomState,
    now_ms: i64,
) -> Result<RoomState, SweepError> {
    let leftovers = live.unheartbeated_before(now_ms - UNHEARTBEATED_GRACE_MS);
    if leftovers.is_empty() {
        return Ok(live);
    }
    let pruned = prune_leftovers(store, room_id, &leftovers, now_ms)
        .await
        .map_err(|err| SweepError::Store(DeleteError::Store(format!("{err:?}"))))?;
    Ok(pruned.unwrap_or(live))
}

/// One sweep pass at `now_ms`: read candidates from `registry`, recheck each
/// against live Valkey `store`, and delete through [`remove_room_data`]
/// plus the registry row. Rooms still live on sockets (`is_live`), rooms
/// whose live state is gone (stale registry rows are cleaned), and rooms
/// the live recheck keeps are skipped. Idempotent: re-running over the same
/// registry deletes nothing new.
pub async fn sweep_once(
    store: &Store,
    now_ms: i64,
    is_live: &(dyn Fn(&str) -> bool + Send + Sync),
) -> Result<SweepOutcome, SweepError> {
    let cutoff = from_unix_millis(now_ms) - time::Duration::milliseconds(TEMP_ROOM_EMPTY_TTL_MS);
    let candidates = store
        .rooms
        .sweep_candidates(cutoff)
        .await
        .map_err(SweepError::Registry)?;
    let mut outcome = SweepOutcome {
        checked: candidates.len(),
        deleted: 0,
    };
    for candidate in &candidates {
        if sweep_candidate(store, candidate, now_ms, is_live).await? {
            outcome.deleted += 1;
        }
    }
    outcome.log_sweep();
    Ok(outcome)
}

/// Run [`sweep_once`] now and then every `interval` until `shutdown` fires.
/// `live_rooms` snapshots the rooms with connected sockets before each pass
/// (the registry lives in the WS state; the sweep module stays store-only).
/// Store failures warn and retry on the next tick.
pub fn spawn_sweep_task_with_shutdown<L, Fut>(
    store: Store,
    interval: Duration,
    mut shutdown: tokio::sync::watch::Receiver<bool>,
    live_rooms: L,
) -> tokio::task::JoinHandle<()>
where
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
                () = tokio::time::sleep(interval) => {}
            }
        }
    })
}

impl SweepOutcome {
    /// Counts only at info: no room names or slugs (see module docs).
    fn log_sweep(self) {
        if self.deleted > 0 {
            self.log_sweep_deleted();
        } else {
            self.log_sweep_empty();
        }
    }

    fn log_sweep_deleted(self) {
        tracing::info!(
            checked = self.checked,
            deleted = self.deleted,
            "temporary room sweep deleted rooms"
        );
    }

    fn log_sweep_empty(self) {
        tracing::debug!(
            checked = self.checked,
            "temporary room sweep: nothing to delete"
        );
    }
}
