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
//!    commit (durable or ephemeral) landed since the caller's read.
//! 4. Commit the durable half (one SQL transaction, fenced on `rooms.revision`
//!    as read in step 3). A lost fence is a `Conflict`.
//! 5. One Valkey script checks the lock token and the fence, then writes the
//!    ephemeral half and the changed resolved items. A refused script after
//!    step 4 is an error, not a `Conflict`: the durable half is already written,
//!    and a retry would replay the operation on top of it.
//! 6. Release the lock by token (compare-and-delete).
//!
//! The only window that is not closed is a holder that stops running for longer
//! than the lock TTL between steps 4 and 5. Then step 5 refuses and the caller
//! gets an error; the durable half keeps its change without the ephemeral half.
//! That case is reported, not repaired (see the store architecture notes).
//!
//! Removing an item deletes its resolved key in the same script as the fence
//! bump, so a resolve result for a removed item finds the fence moved and
//! writes nothing; no orphan key can outlive the item. A resolver write that
//! changes only resolved items still bumps the structural revision, so it commits
//! the durable row (the counter) as well as the item key.

use std::collections::{HashMap, HashSet};

use bakawatch_schema::room::split::{DurableRoom, EphemeralRoom, merge, split};
use bakawatch_schema::room::{DurableItem, ResolvedItem, RoomState};

use super::LiveRoomsRepo;
use super::lock::RoomLock;
use crate::repos::room_record::{
    CommitWrite, encode_resolved, ephemeral_commit, ephemeral_load, load_resolved, load_states,
};
use crate::room_state::{CasOutcome, LockedUpdate, RoomStoreError};
use crate::valkey::{StoreError, keys};

impl LiveRoomsRepo {
    /// Store `next` only when the ephemeral revision still equals `expected`,
    /// under the room lock. Returns the stored record (revision `expected + 1`)
    /// on success, the current record on a conflict, and `Missing` when the
    /// room has no row.
    ///
    /// # Errors
    ///
    /// A SQL, Valkey, or serialization failure, or a commit that wrote the
    /// durable half and then lost its lock (see the module doc).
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
    /// A SQL, Valkey, or serialization failure, or a commit that wrote the
    /// durable half and then lost its lock (see the module doc).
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

    /// The commit steps 2 to 5 of the module doc, under the lock `token`.
    pub(super) async fn cas_locked(
        &self,
        room_id: &str,
        token: &str,
        expected: u64,
        next: RoomState,
    ) -> Result<CasOutcome, RoomStoreError> {
        if !self.room_lock_held(room_id, token).await? {
            return Ok(CasOutcome::Conflict(self.current_state(room_id).await?));
        }
        let Some(loaded) = self.sql.load_durable_room(room_id).await? else {
            return Ok(CasOutcome::Missing);
        };
        let stored = ephemeral_load(&self.cache, room_id).await?;
        let current = stored.as_ref().map_or(0, |live| live.revision);
        if current != expected {
            return Ok(CasOutcome::Conflict(self.current_state(room_id).await?));
        }
        let parts = split(&next);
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
            return Ok(CasOutcome::Applied(next));
        }
        let durable: DurableRoom = if durable_changed {
            if !self.sql.commit_durable(&loaded, &parts.durable).await? {
                return Ok(CasOutcome::Conflict(self.current_state(room_id).await?));
            }
            parts.durable
        } else {
            loaded.record.clone()
        };
        let fence = stored.as_ref().map(|_| expected);
        if !self
            .write_valkey(room_id, token, durable_changed, fence, &ephemeral, &items)
            .await?
        {
            return Ok(CasOutcome::Conflict(self.current_state(room_id).await?));
        }
        let saved = merge(durable, ephemeral, &parts.resolved);
        self.publish(&saved).await;
        Ok(CasOutcome::Applied(saved))
    }

    /// Step 7: the Valkey script. `Ok(true)` when it wrote. A refusal with no
    /// durable write before it is `Ok(false)` (nothing changed). A refusal after
    /// the durable write is an error: the durable half is already committed, so
    /// a retry would replay the operation on top of it.
    async fn write_valkey(
        &self,
        room_id: &str,
        token: &str,
        durable_changed: bool,
        fence: Option<u64>,
        ephemeral: &EphemeralRoom,
        items: &[(String, String)],
    ) -> Result<bool, RoomStoreError> {
        match ephemeral_commit(&self.cache, room_id, token, fence, ephemeral, items).await? {
            CommitWrite::Applied => Ok(true),
            refused if durable_changed => {
                tracing::error!(room = %room_id, ?refused, "room commit lost its lock after the durable write");
                Err(RoomStoreError::Store(StoreError::client_detail(
                    "room record",
                    "commit lost its lock after the durable write",
                )))
            }
            CommitWrite::FenceMismatch | CommitWrite::LockLost => Ok(false),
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

    /// The current merged record, read fresh (the conflict report).
    async fn current_state(&self, room_id: &str) -> Result<Option<RoomState>, RoomStoreError> {
        let Some(row) = self.sql.load_durable_room(room_id).await? else {
            return Ok(None);
        };
        Ok(load_states(Some(&self.cache), vec![row]).await?.pop())
    }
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

/// The Valkey writes for one commit: `(key, json)` for each resolved item
/// whose state changed (an empty json deletes the key back to pending), and
/// `(key, "")` for each item the commit removes.
fn item_writes(
    loaded: &DurableRoom,
    next: &DurableRoom,
    resolved: &HashMap<String, ResolvedItem>,
    loaded_items: &HashMap<String, ResolvedItem>,
) -> Result<Vec<(String, String)>, RoomStoreError> {
    let room_id = next.room_id.as_str();
    let next_ids: HashSet<&str> = next.playlist.iter().map(|item| item.id.as_str()).collect();
    let mut writes = Vec::new();
    for item in &loaded.playlist {
        if !next_ids.contains(item.id.as_str()) {
            writes.push((keys::room_resolved(room_id, &item.id), String::new()));
        }
    }
    for item in &next.playlist {
        let Some(next_state) = resolved.get(&item.id) else {
            continue;
        };
        let effective = loaded_items
            .get(&item.id)
            .cloned()
            .unwrap_or_else(|| ResolvedItem::pending(&item.source_kind));
        if *next_state == effective {
            continue;
        }
        let json = encode_resolved(next_state, &item.source_kind)?;
        writes.push((keys::room_resolved(room_id, &item.id), json));
    }
    Ok(writes)
}
