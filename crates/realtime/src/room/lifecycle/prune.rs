//! Owner succession on prune.
//!
//! When the owner's last socket leaves a room, [`schedule_owner_prune`]
//! queues the room in `room:pending-prunes` with a deadline
//! [`OWNER_PRUNE_GRACE_MS`] ahead. A user owner whose account no longer
//! exists is due at once. [`prune_once`] runs on a timer: each due room
//! whose owner is still absent moves to [`prune_successor`] through
//! [`transfer_ownership_on_prune`], written with the room-state CAS, so the
//! log entry and the owner fields land together. Rooms whose owner came
//! back, whose state is gone, or that have no successor leave the queue
//! unchanged. A room whose CAS conflicts stays queued for the next pass.
//!
//! [`prune_successor`]: bakawatch_schema::room::rules::ownership::prune_successor

use std::future::Future;
use std::time::Duration;

use tokio::sync::watch;
use tokio::task::JoinHandle;

use bakawatch_schema::room::rules::actionlog::action_log_limit;
use bakawatch_schema::room::rules::ownership::{OwnerKindResolver, transfer_ownership_on_prune};
use bakawatch_schema::room::rules::state::now_ms;
use bakawatch_schema::room::{OwnerKind, RoomState};
use bakawatch_store::Store;
use bakawatch_store::repos::live::CasOutcome;
use bakawatch_store::sql::SqlStoreError;

/// Grace between the owner leaving and the succession: 60 s.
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
    /// Rooms whose ownership moved to a successor.
    pub transferred: usize,
}

fn store_err(err: &dyn std::fmt::Debug) -> PruneError {
    PruneError::Store(format!("{err:?}"))
}

/// Production [`OwnerKindResolver`]: an identity with an account row is a
/// user, anything else is anonymous. Reads SQL through the accounts repo.
#[derive(Clone, Debug)]
pub struct AccountKind {
    store: Store,
}

impl AccountKind {
    /// Resolver over the connected store.
    #[must_use]
    pub fn new(store: Store) -> Self {
        Self { store }
    }
}

impl OwnerKindResolver for AccountKind {
    type Error = SqlStoreError;

    fn resolve_owner_kind(
        &self,
        user_id: &str,
    ) -> impl Future<Output = Result<OwnerKind, Self::Error>> + Send {
        let store = self.store.clone();
        let uid = user_id.to_owned();
        async move {
            let account = store.accounts.find_by_uid(&uid).await?;
            Ok(if account.is_some() {
                OwnerKind::User
            } else {
                OwnerKind::Anonymous
            })
        }
    }
}

/// Queue `room_id` for owner succession after `owner_id` (of `owner_kind`)
/// left it. A user owner whose account is gone is due now; anyone else gets
/// [`OWNER_PRUNE_GRACE_MS`] from `now`.
///
/// # Errors
/// [`PruneError::Store`] when the account lookup or the queue write fails.
pub async fn schedule_owner_prune(
    store: &Store,
    room_id: &str,
    owner_id: &str,
    owner_kind: OwnerKind,
    now: i64,
) -> Result<(), PruneError> {
    let account_gone = owner_kind == OwnerKind::User
        && store
            .accounts
            .find_by_uid(owner_id)
            .await
            .map_err(|err| store_err(&err))?
            .is_none();
    let due_at = if account_gone {
        now
    } else {
        now.saturating_add(OWNER_PRUNE_GRACE_MS)
    };
    store
        .live
        .mark_pending_prune(room_id, due_at)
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
        transferred: 0,
    };
    for room_id in &due {
        if prune_room(store, room_id, now, configured_action_log_limit).await? {
            outcome.transferred += 1;
        }
    }
    if outcome.transferred > 0 {
        tracing::info!(
            transferred = outcome.transferred,
            "owner succession applied"
        );
    }
    Ok(outcome)
}

/// Settle one due room; `true` when its owner moved.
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
    if state.participants.contains_key(&state.owner_id) {
        dequeue(store, room_id).await?;
        return Ok(false);
    }
    let next = successor_state(store, &state, now, configured_action_log_limit).await?;
    let Some(next) = next else {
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

/// `state` with ownership moved to its successor, or `None` when no other
/// participant can take it.
async fn successor_state(
    store: &Store,
    state: &RoomState,
    now: i64,
    configured_action_log_limit: u32,
) -> Result<Option<RoomState>, PruneError> {
    let mut next = state.clone();
    let resolver = AccountKind::new(store.clone());
    let moved = transfer_ownership_on_prune(
        &mut next,
        &resolver,
        now,
        action_log_limit(configured_action_log_limit),
    )
    .await
    .map_err(|err| store_err(&err))?;
    Ok(moved.map(|_| next))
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
