//! The fenced room-state commit.
//!
//! The fence is the ephemeral revision: every successful commit moves it, so
//! a concurrent writer of any half is caught. A commit holds the per-room
//! lock `room:{id}:cas-lock` (SET NX, short TTL) for its whole length, so no
//! second commit moves the fence between the durable write and the Valkey
//! write. A lock that is busy reads as a conflict and the caller retries. Order: the fence is read first,
//! the durable half is committed (one SQL transaction, fenced on
//! `rooms.revision`), then the ephemeral half and the changed resolved items
//! are written in one Valkey script that re-checks the fence. A resolver
//! write that changes only resolved items commits no SQL at all.
//!
//! Removing an item deletes its resolved key in the same script as the
//! fence bump, so a resolve result for a removed item finds the fence moved
//! and writes nothing; no orphan key can outlive the item.

use std::collections::{HashMap, HashSet};

use bakawatch_schema::room::split::{DurableRoom, EphemeralRoom, merge, split};
use bakawatch_schema::room::{DurableItem, ResolvedItem, RoomState};

use super::LiveRoomsRepo;
use crate::repos::room_record::{
    encode_resolved, ephemeral_commit, ephemeral_load, load_resolved, load_states,
};
use crate::room_state::{CasOutcome, RoomStoreError};
use crate::valkey::keys;

impl LiveRoomsRepo {
    /// Store `next` only when the ephemeral revision still equals `expected`.
    /// Returns the stored record (revision `expected + 1`) on success, the
    /// current record on a conflict, and `Missing` when the room has no row.
    ///
    /// # Errors
    ///
    /// A SQL, Valkey, or serialization failure.
    pub async fn cas_state(
        &self,
        room_id: &str,
        expected: u64,
        next: RoomState,
    ) -> Result<CasOutcome, RoomStoreError> {
        // One commit per room at a time. The durable write (SQL) and the
        // fenced Valkey write are two steps; without the lock another
        // commit can move the ephemeral fence between them. The durable row
        // is then already written, the Valkey write conflicts, and the retry
        // replays the op on top of its own half-applied write.
        let lock = keys::room_cas_lock(room_id);
        let token = crate::leases::fresh_lock_token();
        if !self
            .cache
            .try_acquire(&lock, &token, CAS_LOCK_TTL_SECS)
            .await?
        {
            return Ok(CasOutcome::Conflict(self.current_state(room_id).await?));
        }
        let outcome = Box::pin(self.cas_locked(room_id, expected, next)).await;
        let _ = self.cache.release_lease(&lock, &token).await;
        outcome
    }

    async fn cas_locked(
        &self,
        room_id: &str,
        expected: u64,
        next: RoomState,
    ) -> Result<CasOutcome, RoomStoreError> {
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
        if !ephemeral_commit(&self.cache, room_id, fence, &ephemeral, &items).await? {
            return Ok(CasOutcome::Conflict(self.current_state(room_id).await?));
        }
        let saved = merge(durable, ephemeral, &parts.resolved);
        self.publish(&saved).await;
        Ok(CasOutcome::Applied(saved))
    }

    /// The current merged record, read fresh (the conflict report).
    async fn current_state(&self, room_id: &str) -> Result<Option<RoomState>, RoomStoreError> {
        let Some(row) = self.sql.load_durable_room(room_id).await? else {
            return Ok(None);
        };
        Ok(load_states(Some(&self.cache), vec![row]).await?.pop())
    }
}

/// TTL of the per-room commit lock. A commit holds it for milliseconds; the
/// TTL only bounds a lock left behind by a crashed process.
const CAS_LOCK_TTL_SECS: u64 = 2;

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
