//! Owner succession on prune.
//!
//! When the last connected owner leaves a room, [`schedule_owner_prune`]
//! queues the room in `room:pending-prunes` with a deadline
//! [`OWNER_PRUNE_GRACE_MS`] ahead. [`prune_once`] runs on a timer: each due
//! room that still has no connected owner gets a new owner through
//! [`RoomState::promote_successor`]: the oldest connected moderator, else the
//! oldest connected guest. The change is written with the room-state CAS, so
//! the log entry and the role land together. Rooms that have a connected
//! owner again, whose state is gone, or with no connected candidate leave
//! the queue unchanged. A room whose CAS conflicts stays queued for the next
//! pass.
//!
//! [`RoomState::promote_successor`]: bakawatch_schema::room::RoomState::promote_successor

use std::time::Duration;

use tokio::sync::watch;
use tokio::task::JoinHandle;

use bakawatch_schema::room::RoomState;
use bakawatch_schema::room::rules::actionlog::action_log_limit;
use bakawatch_schema::room::rules::state::now_ms;
use bakawatch_store::Store;
use bakawatch_store::repos::live::CasOutcome;

/// Grace between the last connected owner leaving and the succession: 60 s.
pub const OWNER_PRUNE_GRACE_MS: i64 = 60_000;
/// How often the prune pass runs. Short against the grace so a due room is
/// handled soon after its deadline.
pub const PRUNE_PASS_INTERVAL: Duration = Duration::from_secs(5);
/// Most rooms one pass takes from the queue.
const PRUNE_BATCH: usize = 100;

/// Why a prune step failed. The next pass retries.
#[derive(Debug)]
pub enum PruneError {
    /// A Valkey, SQL or serialization failure, with its debug text.
    Store(String),
}

/// Outcome of one [`prune_once`] pass.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PruneOutcome {
    /// Rooms taken from the queue (due at the pass time).
    pub due: usize,
    /// Rooms that gained an owner.
    pub promoted: usize,
}

fn store_err(err: &dyn std::fmt::Debug) -> PruneError {
    PruneError::Store(format!("{err:?}"))
}

/// Queue `room_id` for owner succession after its last connected owner left.
/// The room is due [`OWNER_PRUNE_GRACE_MS`] after `now`. Re-queuing moves
/// the deadline.
///
/// # Errors
/// [`PruneError::Store`] when the queue write fails.
pub async fn schedule_owner_prune(
    store: &Store,
    room_id: &str,
    now: i64,
) -> Result<(), PruneError> {
    store
        .live
        .mark_pending_prune(room_id, now.saturating_add(OWNER_PRUNE_GRACE_MS))
        .await
        .map_err(|err| store_err(&err))
}

/// One pass at `now`: take up to [`PRUNE_BATCH`] due rooms and settle each.
///
/// # Errors
/// [`PruneError::Store`] when the queue read fails; per-room failures stop
/// the pass and leave the rest queued.
pub async fn prune_once(
    store: &Store,
    now: i64,
    configured_action_log_limit: u32,
) -> Result<PruneOutcome, PruneError> {
    let due = store
        .live
        .pending_prunes_due(now, PRUNE_BATCH)
        .await
        .map_err(|err| store_err(&err))?;
    let mut outcome = PruneOutcome {
        due: due.len(),
        promoted: 0,
    };
    for room_id in &due {
        if prune_room(store, room_id, now, configured_action_log_limit).await? {
            outcome.promoted += 1;
        }
    }
    if outcome.promoted > 0 {
        tracing::info!(promoted = outcome.promoted, "owner succession applied");
    }
    Ok(outcome)
}

/// Settle one due room; `true` when it gained an owner.
async fn prune_room(
    store: &Store,
    room_id: &str,
    now: i64,
    configured_action_log_limit: u32,
) -> Result<bool, PruneError> {
    let Some(state) = store
        .live
        .get_state(room_id)
        .await
        .map_err(|err| store_err(&err))?
    else {
        dequeue(store, room_id).await?;
        return Ok(false);
    };
    let Some(next) = successor_state(&state, now, configured_action_log_limit) else {
        dequeue(store, room_id).await?;
        return Ok(false);
    };
    match store
        .live
        .cas_state(room_id, state.revision, next)
        .await
        .map_err(|err| store_err(&err))?
    {
        CasOutcome::Applied(_) => {
            dequeue(store, room_id).await?;
            Ok(true)
        }
        // Lost the race to another writer (a join, a role change): keep the
        // room queued and judge it again on the next pass.
        CasOutcome::Conflict(_) => Ok(false),
        CasOutcome::Missing => {
            dequeue(store, room_id).await?;
            Ok(false)
        }
    }
}

/// `state` with a successor promoted to owner, or `None` when no change is
/// due (a connected owner exists, or no connected participant can take it).
fn successor_state(
    state: &RoomState,
    now: i64,
    configured_action_log_limit: u32,
) -> Option<RoomState> {
    let mut next = state.clone();
    next.promote_successor(now, action_log_limit(configured_action_log_limit))?;
    Some(next)
}

async fn dequeue(store: &Store, room_id: &str) -> Result<(), PruneError> {
    store
        .live
        .remove_from_pending(room_id)
        .await
        .map_err(|err| store_err(&err))
}

/// Run [`prune_once`] now and then every `interval` until `shutdown` fires.
/// Store failures warn and retry on the next tick.
#[must_use]
pub fn spawn_prune_task_with_shutdown(
    store: Store,
    interval: Duration,
    mut shutdown: watch::Receiver<bool>,
    configured_action_log_limit: u32,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            if *shutdown.borrow() {
                break;
            }
            if let Err(err) = prune_once(&store, now_ms(), configured_action_log_limit).await {
                tracing::warn!("owner prune pass failed: {err:?}");
            }
            tokio::select! {
                _ = shutdown.changed() => break,
                () = tokio::time::sleep(interval) => {}
            }
        }
    })
}
