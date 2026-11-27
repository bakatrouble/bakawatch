//! Room record reads and the Valkey halves: the merge of durable rows with
//! their live state and resolved items, the room-state commit script, and the
//! key moves a rename needs.
//!
//! The durable half is read and written in SQL (`crate::sql`); this module
//! holds the Valkey side: `room:{id}:state` (the ephemeral half) and
//! `room:{id}:resolved:{item}` (one resolved item each). Reads merge all of
//! them in one MGET per key family, for a page of rooms as for one room.

use std::collections::HashMap;

use bakawatch_schema::room::split::EphemeralRoom;
use bakawatch_schema::room::{ItemSourceKind, ResolvedItem, RoomState};

use crate::sql::SqlStoreError;
use crate::sql::helpers::room_load::DurableRow;
use crate::valkey::{StoreError, keys};

/// Keys per MGET: keeps one read bounded on a long list of rooms.
const MGET_CHUNK: usize = 1000;

/// Merge durable rows with their live halves, in row order. A row without a
/// state key reads as fresh live defaults; without a resolved key an item
/// reads as pending. `cache` is `None` on SQL-only handles (tests), which
/// read every room as having no live half.
pub(crate) async fn load_states(
    cache: Option<&crate::valkey::Store>,
    rows: Vec<DurableRow>,
) -> Result<Vec<RoomState>, SqlStoreError> {
    let Some(cache) = cache else {
        return Ok(rows
            .into_iter()
            .map(|row| {
                let now = row.record.updated_at;
                RoomState::merge(row.record, EphemeralRoom::empty(now), &HashMap::new())
            })
            .collect());
    };
    let state_keys: Vec<String> = rows
        .iter()
        .map(|row| keys::room_state(&row.record.room_id))
        .collect();
    let states = cache.read_keys(&state_keys).await?;
    let mut resolved_keys = Vec::new();
    for row in &rows {
        for item in &row.record.playlist {
            resolved_keys.push(keys::room_resolved(&row.record.room_id, &item.id));
        }
    }
    let resolved_raw = cache.read_keys(&resolved_keys).await?;
    let mut resolved_by_key: HashMap<String, ResolvedItem> = HashMap::new();
    for (key, raw) in resolved_keys.into_iter().zip(resolved_raw) {
        if let Some(item) = raw.and_then(|json| decode_resolved(&key, &json)) {
            resolved_by_key.insert(key, item);
        }
    }
    let mut out = Vec::with_capacity(rows.len());
    for (row, raw) in rows.into_iter().zip(states) {
        let ephemeral = raw.and_then(|json| serde_json::from_str::<EphemeralRoom>(&json).ok());
        let room_id = row.record.room_id.clone();
        let mut resolved = HashMap::new();
        for item in &row.record.playlist {
            let key = keys::room_resolved(&room_id, &item.id);
            if let Some(found) = resolved_by_key.remove(&key) {
                resolved.insert(item.id.clone(), found);
            }
        }
        let ephemeral = ephemeral.unwrap_or_else(|| EphemeralRoom::empty(row.record.updated_at));
        out.push(RoomState::merge(row.record, ephemeral, &resolved));
    }
    Ok(out)
}

/// Decode one resolved item. A corrupt value reads as absent (the item is
/// pending and resolves again on its next play), and the fault is logged.
fn decode_resolved(key: &str, json: &str) -> Option<ResolvedItem> {
    match serde_json::from_str(json) {
        Ok(item) => Some(item),
        Err(err) => {
            tracing::warn!(key = %key, %err, "room resolved item corrupt, reading as pending");
            None
        }
    }
}

/// Store the room-state commit: the ephemeral half and the item writes
/// (`(key, json)`, where an empty json deletes the key), in one script. With
/// `expected` set, the write is fenced on the stored revision and an absent
/// state key refuses it (the room is gone). `Ok(false)` means the fence did
/// not match and nothing was written.
/// What the Valkey commit script did with a commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CommitWrite {
    /// The state and item keys were written.
    Applied,
    /// The fence moved (or the state key is gone): nothing was written.
    FenceMismatch,
    /// The caller's lock is no longer held under its token: nothing was written.
    LockLost,
}

/// The stored JSON of a resolved item, or empty when the item is in its
/// pending state (the key is then deleted, not written).
pub(crate) fn encode_resolved(
    item: &ResolvedItem,
    source_kind: ItemSourceKind,
) -> Result<String, StoreError> {
    if *item == ResolvedItem::pending(source_kind) {
        return Ok(String::new());
    }
    serde_json::to_string(item)
        .map_err(|err| StoreError::client_detail("room resolved", err.to_string()))
}

fn encode_ephemeral(next: &EphemeralRoom) -> Result<String, StoreError> {
    serde_json::to_string(next)
        .map_err(|err| StoreError::client_detail("room live", err.to_string()))
}

impl crate::valkey::Store {
    /// The resolved items of one room, keyed by item id. Absent keys are
    /// pending and corrupt values read as absent, so they are simply left out.
    pub(crate) async fn load_resolved(
        &self,
        room_id: &str,
        item_ids: &[String],
    ) -> Result<HashMap<String, ResolvedItem>, StoreError> {
        let resolved_keys: Vec<String> = item_ids
            .iter()
            .map(|id| keys::room_resolved(room_id, id))
            .collect();
        let raw = self.read_keys(&resolved_keys).await?;
        let mut out = HashMap::new();
        for ((item_id, key), json) in item_ids.iter().zip(&resolved_keys).zip(raw) {
            if let Some(item) = json.and_then(|json| decode_resolved(key, &json)) {
                out.insert(item_id.clone(), item);
            }
        }
        Ok(out)
    }
}

impl crate::valkey::Store {
    /// Read `keys` in MGET chunks, aligned with the input.
    async fn read_keys(&self, keys: &[String]) -> Result<Vec<Option<String>>, StoreError> {
        let mut out = Vec::with_capacity(keys.len());
        for chunk in keys.chunks(MGET_CHUNK) {
            out.extend(self.mget(chunk).await?);
        }
        Ok(out)
    }
}

impl crate::valkey::Store {
    /// Read the ephemeral half of one room. `None` means no live record exists.
    pub(crate) async fn ephemeral_load(
        &self,
        room_id: &str,
    ) -> Result<Option<EphemeralRoom>, StoreError> {
        let raw: Option<String> = self.get(&keys::room_state(room_id)).await?;
        Ok(raw.and_then(|json| serde_json::from_str(&json).ok()))
    }
}

impl crate::valkey::Store {
    /// Write the ephemeral half without a fence (fresh claim path).
    pub(crate) async fn ephemeral_put(
        &self,
        room_id: &str,
        next: &EphemeralRoom,
    ) -> Result<(), StoreError> {
        let json = encode_ephemeral(next)?;
        self.set(&keys::room_state(room_id), &json).await
    }
}

impl crate::valkey::Store {
    /// Run the commit script: the state key and `items` are written only when
    /// `lock_token` still holds the room's commit lock and `expected` still
    /// matches the fence (`None` writes without a fence, for a state key that
    /// does not exist yet).
    pub(crate) async fn ephemeral_commit(
        &self,
        room_id: &str,
        lock_token: &str,
        expected: Option<u64>,
        next: &EphemeralRoom,
        items: &[(String, String)],
    ) -> Result<CommitWrite, StoreError> {
        let json = encode_ephemeral(next)?;
        let expected = expected.map_or_else(String::new, |rev| rev.to_string());
        let state_key = keys::room_state(room_id);
        let lock_key = keys::room_cas_lock(room_id);
        let mut key_refs: Vec<&str> = vec![state_key.as_str(), lock_key.as_str()];
        let mut argv: Vec<&str> = vec![expected.as_str(), json.as_str(), lock_token];
        for (key, value) in items {
            key_refs.push(key.as_str());
            argv.push(value.as_str());
        }
        let (applied, _current): (i32, String) = self
            .eval(
                crate::valkey::scripts::ROOM_STATE_CAS_SCRIPT,
                &key_refs,
                &argv,
            )
            .await?;
        Ok(match applied {
            1 => CommitWrite::Applied,
            -1 => CommitWrite::LockLost,
            _ => CommitWrite::FenceMismatch,
        })
    }
}

impl crate::valkey::Store {
    /// Move a room's key families from `old_slug` to `new_slug`, including the
    /// resolved key of each item (`item_ids` are the item ids of the room).
    pub(crate) async fn move_live_keys(
        &self,
        old_slug: &str,
        new_slug: &str,
        item_ids: &[String],
    ) -> Result<(), StoreError> {
        let mut owned: Vec<String> = vec![
            keys::room_state(old_slug),
            keys::room_state(new_slug),
            keys::room_identity(old_slug),
            keys::room_identity(new_slug),
            keys::room_pending_prunes().to_owned(),
            keys::playlist_room_previews(old_slug),
            keys::playlist_room_previews(new_slug),
            keys::local_media_room_ids(old_slug),
            keys::local_media_room_ids(new_slug),
            keys::viewer_room_members(old_slug),
            keys::viewer_room_members(new_slug),
        ];
        for item in item_ids {
            owned.push(keys::room_resolved(old_slug, item));
            owned.push(keys::room_resolved(new_slug, item));
        }
        let refs: Vec<&str> = owned.iter().map(String::as_str).collect();
        let _: i64 = self
            .eval(
                crate::valkey::scripts::RENAME_LIVE_KEYS_SCRIPT,
                &refs,
                &[old_slug, new_slug],
            )
            .await?;
        Ok(())
    }
}
