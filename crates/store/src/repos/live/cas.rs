//! The fenced room-state commit.
//!
//! The fence is the ephemeral revision: every successful commit moves it, so
//! a concurrent writer of any half is caught. Every commit runs under the
//! per-room lock (`lock.rs`), and the steps run in this order:
//!
//! 1. Take the lock (waiting for a busy one; a heartbeat renews its TTL).
//! 2. Check the lock is still ours. If not, `Conflict` (nothing written).
//! 3. Read the durable row and the fence. A fence other than `expected` is a
//!    `Conflict`. Every commit moves the fence, so an unchanged fence means no
//!    commit (durable or ephemeral) landed since the caller's read. Then plan
//!    the write set. Planning writes nothing.
//! 4. A commit that changes the durable half opens one SQL write transaction
//!    (`BEGIN IMMEDIATE` on SQLite, plain `BEGIN` on Postgres) and writes the
//!    durable row inside it, fenced on `rooms.revision` as read in step 3. A
//!    lost fence rolls back and is a `Conflict`.
//! 5. One Valkey script checks the lock token and the fence, then writes the
//!    ephemeral half and the changed resolved items. A refusal rolls the SQL
//!    transaction back and is a `Conflict`: nothing is written on either side.
//!    A Valkey error rolls back and is an error. A commit that changes only
//!    resolved items or ephemeral state has no transaction and writes no SQL.
//! 6. `COMMIT` the SQL transaction. Only now does the durable change exist.
//! 7. Release the lock by token (compare-and-delete).
//!
//! Between steps 5 and 6 the Valkey half is written and the SQL row is not.
//! Readers merge both halves, so they can see the new live half with the old
//! durable row for as long as that window lasts. The window is held open by
//! the transaction, not by the lock: a holder that stalls past the lock TTL
//! there loses the lock, but the script already ran under its token, and its
//! `COMMIT` does not depend on the lock. A writer that takes the lock in the
//! meantime is blocked on the SQL write lock (or the row lock), then fenced on
//! `rooms.revision` when it gets there. The one failure left is a `COMMIT` that
//! errors after the script applied. Then the commit restores the prior live
//! values under the same lock token (the commit still holds it). If that
//! restore is refused or fails too, the error and the room id are logged and
//! Valkey stays ahead of SQL. The next commit reads the old durable row, so it
//! cannot repair the change, and the orphan resolved keys stay until the room
//! is removed. This is the known remaining edge (see the store architecture
//! notes).
//!
//! Removing an item deletes its resolved key in the same script as the fence
//! bump, so a resolve result for a removed item finds the fence moved and
//! writes nothing; no orphan key can outlive the item. A resolver write-back
//! that changes only resolved items (or nothing durable) writes no SQL.

use std::collections::{HashMap, HashSet};
#[cfg(any(test, feature = "test-helpers"))]
use std::future::Future;

use bakawatch_schema::room::split::{DurableRoom, EphemeralRoom};
use bakawatch_schema::room::{DurableItem, ResolvedItem, RoomState};
use sea_orm::DatabaseTransaction;

use super::LiveRoomsRepo;
use super::lock::RoomLock;
use crate::repos::live::{CasOutcome, LockedUpdate, RoomStoreError};
use crate::repos::room_record::{
    CommitWrite, encode_resolved, ephemeral_commit, ephemeral_load, load_resolved, load_states,
};
use crate::sql::SqlStoreError;
use crate::sql::helpers::room_load::DurableRow;
use crate::valkey::{StoreError, keys};
use bakawatch_schema::room::SplitRoom;

impl LiveRoomsRepo {
    /// Store `next` only when the ephemeral revision still equals `expected`,
    /// under the room lock. Returns the stored record (revision `expected + 1`)
    /// on success, the current record on a conflict, and `Missing` when the
    /// room has no row.
    ///
    /// # Errors
    ///
    /// A SQL or Valkey failure, or a serialization failure.
    pub async fn cas_state(
        &self,
        room_id: &str,
        expected: u64,
        next: RoomState,
    ) -> Result<CasOutcome, RoomStoreError> {
        let Some(lock) = self.acquire_room_lock(room_id).await? else {
            return Ok(CasOutcome::Conflict(self.current_state(room_id).await?));
        };
        let outcome = Box::pin(self.cas_locked(room_id, &lock.token, expected, next)).await;
        self.release_room_lock(lock).await;
        outcome
    }

    /// Read-modify-write the room under its lock: `mutate` runs on the record
    /// as it is while the lock is held, so no other commit can interleave. A
    /// mutation that changes nothing stores nothing.
    ///
    /// # Errors
    ///
    /// A SQL or Valkey failure, or a serialization failure.
    pub async fn update_locked<T, E>(
        &self,
        room_id: &str,
        mut mutate: impl FnMut(&mut RoomState) -> Result<T, E>,
    ) -> Result<LockedUpdate<T, E>, RoomStoreError> {
        let Some(lock) = self.acquire_room_lock(room_id).await? else {
            return Ok(LockedUpdate::Busy);
        };
        let outcome = Box::pin(self.update_under_lock(room_id, &lock, &mut mutate)).await;
        self.release_room_lock(lock).await;
        outcome
    }

    async fn update_under_lock<T, E>(
        &self,
        room_id: &str,
        lock: &RoomLock,
        mutate: &mut impl FnMut(&mut RoomState) -> Result<T, E>,
    ) -> Result<LockedUpdate<T, E>, RoomStoreError> {
        let Some(current) = self.get_state(room_id).await? else {
            return Ok(LockedUpdate::NotFound);
        };
        let mut next = current.clone();
        let value = match mutate(&mut next) {
            Ok(value) => value,
            Err(err) => return Ok(LockedUpdate::Refused(err)),
        };
        if next == current {
            return Ok(LockedUpdate::Applied(Box::new(current), value));
        }
        match self
            .cas_locked(room_id, &lock.token, current.revision, next)
            .await?
        {
            CasOutcome::Applied(saved) => Ok(LockedUpdate::Applied(Box::new(saved), value)),
            CasOutcome::Missing => Ok(LockedUpdate::NotFound),
            CasOutcome::Conflict(_) => Ok(LockedUpdate::Conflict),
        }
    }

    /// The commit steps 2 to 7 of the module doc, under the lock `token`.
    pub(super) async fn cas_locked(
        &self,
        room_id: &str,
        token: &str,
        expected: u64,
        next: RoomState,
    ) -> Result<CasOutcome, RoomStoreError> {
        match self.plan_commit(room_id, token, expected, next).await? {
            Planned::Done(outcome) => Ok(*outcome),
            Planned::Write(plan) => self.execute_commit(room_id, token, plan).await,
        }
    }

    /// Test seam: the commit steps under a lock `token` the caller claims to
    /// hold, without taking the lock. Lets a test play a holder whose lock
    /// expired.
    #[doc(hidden)]
    pub async fn cas_state_as_holder(
        &self,
        room_id: &str,
        token: &str,
        expected: u64,
        next: RoomState,
    ) -> Result<CasOutcome, RoomStoreError> {
        Box::pin(self.cas_locked(room_id, token, expected, next)).await
    }

    /// Test seam: [`cas_state_as_holder`](Self::cas_state_as_holder) with
    /// `pause` run after the plan is fixed and before the Valkey script. A test
    /// uses it to move the live half under the holder, so the script refuses.
    #[doc(hidden)]
    #[cfg(any(test, feature = "test-helpers"))]
    pub async fn cas_state_as_holder_paused<F, Fut>(
        &self,
        room_id: &str,
        token: &str,
        expected: u64,
        next: RoomState,
        pause: F,
    ) -> Result<CasOutcome, RoomStoreError>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = ()>,
    {
        match self.plan_commit(room_id, token, expected, next).await? {
            Planned::Done(outcome) => Ok(*outcome),
            Planned::Write(plan) => {
                pause().await;
                self.execute_commit(room_id, token, plan).await
            }
        }
    }

    /// Steps 2 and 3 and the plan of step 4: reads only. Returns the outcome
    /// when nothing needs writing or the commit is refused.
    async fn plan_commit(
        &self,
        room_id: &str,
        token: &str,
        expected: u64,
        next: RoomState,
    ) -> Result<Planned, RoomStoreError> {
        if !self.room_lock_held(room_id, token).await? {
            return Ok(Planned::Done(Box::new(CasOutcome::Conflict(
                self.current_state(room_id).await?,
            ))));
        }
        let Some(loaded) = self.sql.load_durable_room(room_id).await? else {
            return Ok(Planned::Done(Box::new(CasOutcome::Missing)));
        };
        let stored = ephemeral_load(&self.cache, room_id).await?;
        let current = stored.as_ref().map_or(0, |live| live.revision);
        if current != expected {
            return Ok(Planned::Done(Box::new(CasOutcome::Conflict(
                self.current_state(room_id).await?,
            ))));
        }
        let parts = SplitRoom::from(&next);
        let loaded_items =
            load_resolved(&self.cache, room_id, &item_ids(&loaded.record.playlist)).await?;
        let items = item_writes(
            &loaded.record,
            &parts.durable,
            &parts.resolved,
            &loaded_items,
        )?;
        let durable_changed = !same_durable(&loaded.record, &parts.durable);
        let mut ephemeral: EphemeralRoom = parts.ephemeral;
        ephemeral.revision = expected.saturating_add(1);
        let ephemeral_changed = stored
            .as_ref()
            .is_none_or(|live| !same_ephemeral(live, &ephemeral));
        if !durable_changed && items.is_empty() && !ephemeral_changed {
            return Ok(Planned::Done(Box::new(CasOutcome::Applied(next))));
        }
        let saved_durable: DurableRoom = if durable_changed {
            parts.durable.clone()
        } else {
            loaded.record.clone()
        };
        let saved = RoomState::merge(saved_durable, ephemeral.clone(), &parts.resolved);
        Ok(Planned::Write(Box::new(CommitPlan {
            loaded,
            durable: durable_changed.then_some(parts.durable),
            fence: stored.as_ref().map(|_| expected),
            stored,
            ephemeral,
            items,
            saved,
        })))
    }

    /// Steps 4 to 6 of the module doc for a planned write. `Conflict` when the
    /// durable fence or the script refuses (nothing written).
    async fn execute_commit(
        &self,
        room_id: &str,
        token: &str,
        plan: Box<CommitPlan>,
    ) -> Result<CasOutcome, RoomStoreError> {
        let written = match &plan.durable {
            Some(durable) => {
                self.write_durable_and_live(room_id, token, &plan, durable)
                    .await?
            }
            None => self.write_live(room_id, token, &plan).await?,
        };
        if !written {
            return Ok(CasOutcome::Conflict(self.current_state(room_id).await?));
        }
        self.publish(&plan.saved).await;
        Ok(CasOutcome::Applied(plan.saved))
    }

    /// The live half and the resolved items alone (no SQL transaction).
    async fn write_live(
        &self,
        room_id: &str,
        token: &str,
        plan: &CommitPlan,
    ) -> Result<bool, RoomStoreError> {
        Ok(self.run_script(room_id, token, plan).await? == CommitWrite::Applied)
    }

    /// Steps 4 to 6: the durable write, the script, and the `COMMIT`, in one
    /// transaction. A refusal or error before `COMMIT` rolls it back.
    async fn write_durable_and_live(
        &self,
        room_id: &str,
        token: &str,
        plan: &CommitPlan,
        durable: &DurableRoom,
    ) -> Result<bool, RoomStoreError> {
        let txn = self.sql.begin_room_commit().await?;
        match self
            .write_in_transaction(&txn, room_id, token, plan, durable)
            .await
        {
            Ok(true) => {
                if let Err(err) = txn.commit().await {
                    self.restore_live(room_id, token, plan).await;
                    return Err(SqlStoreError::from(err).into());
                }
                Ok(true)
            }
            other => {
                rollback(txn).await;
                other
            }
        }
    }

    /// Step 4 and step 5 inside the transaction: the fenced durable write,
    /// then the script. `Ok(false)` when either refuses.
    async fn write_in_transaction(
        &self,
        txn: &DatabaseTransaction,
        room_id: &str,
        token: &str,
        plan: &CommitPlan,
        durable: &DurableRoom,
    ) -> Result<bool, RoomStoreError> {
        if !self
            .sql
            .update_durable_in(txn, &plan.loaded, durable)
            .await?
        {
            return Ok(false);
        }
        let outcome = self.run_script(room_id, token, plan).await?;
        if outcome != CommitWrite::Applied {
            tracing::debug!(room = %room_id, ?outcome, "room commit refused by the script; rolled back");
        }
        Ok(outcome == CommitWrite::Applied)
    }

    /// The Valkey script of step 5: the live half and the item writes.
    async fn run_script(
        &self,
        room_id: &str,
        token: &str,
        plan: &CommitPlan,
    ) -> Result<CommitWrite, StoreError> {
        ephemeral_commit(
            &self.cache,
            room_id,
            token,
            plan.fence,
            &plan.ephemeral,
            &plan.item_pairs(),
        )
        .await
    }

    /// Put the live half and the resolved items back to their values before
    /// the commit. Runs under the same lock token, after a `COMMIT` failure.
    /// A refusal or error is logged; the caller already has the commit error.
    async fn restore_live(&self, room_id: &str, token: &str, plan: &CommitPlan) {
        let Some(prior) = plan.stored.as_ref() else {
            tracing::error!(room = %room_id, "room commit: SQL commit failed after the live write; no prior live half to restore");
            return;
        };
        // The script left the live half at `prior.revision + 1`.
        let fence = prior.revision.saturating_add(1);
        let restored = ephemeral_commit(
            &self.cache,
            room_id,
            token,
            Some(fence),
            prior,
            &plan.prior_pairs(),
        )
        .await;
        log_restore(room_id, &restored);
    }

    /// The current merged record, read fresh (the conflict report).
    async fn current_state(&self, room_id: &str) -> Result<Option<RoomState>, RoomStoreError> {
        let Some(row) = self.sql.load_durable_room(room_id).await? else {
            return Ok(None);
        };
        Ok(load_states(Some(&self.cache), vec![row]).await?.pop())
    }
}

/// What [`LiveRoomsRepo::plan_commit`] decided.
enum Planned {
    /// Nothing to write, or refused before any write.
    Done(Box<CasOutcome>),
    /// A write set to execute.
    Write(Box<CommitPlan>),
}

/// The write set of one commit, fixed before any write.
struct CommitPlan {
    /// The durable row as read in the plan (the SQL fence is its revision).
    loaded: DurableRow,
    /// The durable half to write; `None` when it did not change.
    durable: Option<DurableRoom>,
    /// The live half before the commit (`None` when the state key is absent).
    stored: Option<EphemeralRoom>,
    /// The fence: the live revision the commit expects to find. `None` when no
    /// state key exists yet (the script then writes without a fence).
    fence: Option<u64>,
    /// The live half to store (its revision is `fence + 1`).
    ephemeral: EphemeralRoom,
    /// Resolved-item writes: `(key, new json, prior json)`.
    items: Vec<ItemWrite>,
    /// The record the commit stores, returned and published.
    saved: RoomState,
}

impl CommitPlan {
    /// The `(key, json)` pairs the script writes.
    fn item_pairs(&self) -> Vec<(String, String)> {
        self.items
            .iter()
            .map(|write| (write.key.clone(), write.value.clone()))
            .collect()
    }

    /// The `(key, json)` pairs that put the items back to their prior values.
    fn prior_pairs(&self) -> Vec<(String, String)> {
        self.items
            .iter()
            .map(|write| (write.key.clone(), write.prior.clone()))
            .collect()
    }
}

/// One resolved-item key of a commit.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ItemWrite {
    key: String,
    /// The value to store; empty deletes the key (back to pending).
    value: String,
    /// The value before the commit; empty when the key was absent.
    prior: String,
}

/// Roll back a commit's transaction. A failure is logged: the caller's own
/// error (or refusal) is what it reports.
async fn rollback(txn: DatabaseTransaction) {
    if let Err(err) = txn.rollback().await {
        tracing::error!(error = %err, "room commit: rollback failed");
    }
}

/// Log the outcome of the restore after a failed `COMMIT`.
fn log_restore(room_id: &str, restored: &Result<CommitWrite, StoreError>) {
    let ok = matches!(restored, Ok(CommitWrite::Applied));
    tracing::error!(room = %room_id, restored = ok, ?restored, "room commit: SQL COMMIT failed after the live write; a restore that is not applied leaves Valkey ahead of SQL");
}

fn item_ids(playlist: &[DurableItem]) -> Vec<String> {
    playlist.iter().map(|item| item.id.clone()).collect()
}

/// The durable half ignoring `updated_at`: only a change in a durable field
/// (or the item list) is a durable write. Plain ephemeral activity never is.
fn same_durable(loaded: &DurableRoom, next: &DurableRoom) -> bool {
    let mut probe = next.clone();
    probe.updated_at = loaded.updated_at;
    *loaded == probe
}

/// Equal in every ephemeral field. The stored fence is aligned first: the
/// commit's own fence always differs and is not a change.
fn same_ephemeral(stored: &EphemeralRoom, next: &EphemeralRoom) -> bool {
    let mut probe = next.clone();
    probe.revision = stored.revision;
    *stored == probe
}

/// The Valkey writes for one commit: a [`ItemWrite`] for each resolved item
/// whose state changed (an empty value deletes the key back to pending), and
/// one for each item the commit removes. `prior` is the stored json before the
/// commit, for the restore after a failed `COMMIT`.
fn item_writes(
    loaded: &DurableRoom,
    next: &DurableRoom,
    resolved: &HashMap<String, ResolvedItem>,
    loaded_items: &HashMap<String, ResolvedItem>,
) -> Result<Vec<ItemWrite>, RoomStoreError> {
    let room_id = next.room_id.as_str();
    let next_ids: HashSet<&str> = next.playlist.iter().map(|item| item.id.as_str()).collect();
    let mut writes = Vec::new();
    for item in &loaded.playlist {
        if !next_ids.contains(item.id.as_str()) {
            writes.push(ItemWrite {
                key: keys::room_resolved(room_id, &item.id),
                value: String::new(),
                prior: prior_json(loaded_items, item)?,
            });
        }
    }
    for item in &next.playlist {
        let Some(next_state) = resolved.get(&item.id) else {
            continue;
        };
        let effective = loaded_items
            .get(&item.id)
            .cloned()
            .unwrap_or_else(|| ResolvedItem::pending(item.source_kind));
        if *next_state == effective {
            continue;
        }
        let value = encode_resolved(next_state, item.source_kind)?;
        writes.push(ItemWrite {
            key: keys::room_resolved(room_id, &item.id),
            value,
            prior: prior_json_of(loaded_items, loaded, &item.id)?,
        });
    }
    Ok(writes)
}

/// The stored json of `item` before the commit (`""` when it was pending).
fn prior_json(
    loaded_items: &HashMap<String, ResolvedItem>,
    item: &DurableItem,
) -> Result<String, RoomStoreError> {
    match loaded_items.get(&item.id) {
        Some(state) => Ok(encode_resolved(state, item.source_kind)?),
        None => Ok(String::new()),
    }
}

/// The stored json of the item with `id` in the loaded record, before the commit.
fn prior_json_of(
    loaded_items: &HashMap<String, ResolvedItem>,
    loaded: &DurableRoom,
    id: &str,
) -> Result<String, RoomStoreError> {
    match loaded.playlist.iter().find(|item| item.id == id) {
        Some(item) => prior_json(loaded_items, item),
        None => Ok(String::new()),
    }
}
