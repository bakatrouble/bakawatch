//! Room-record persistence bits shared by both halves: the error and CAS
//! outcome types every record path reports through, and the revision CAS
//! script the ephemeral half runs.
//!
//! The storage itself lives in the store's room-record module: the durable
//! half in SQL, the ephemeral half in the `room:{id}:state` Valkey key.
//! Nothing here touches an inner handle.

use bakawatch_schema::room::RoomState;
use thiserror::Error;

/// The room-state commit: replaces the ephemeral half and the per-item
/// resolved keys in one step, fenced on the room state revision and on the
/// per-room commit lock.
/// `KEYS[1]` is the room state key, `KEYS[2]` the room's commit lock, and
/// `KEYS[k]` (k >= 3) one resolved-item key. `ARGV[1]` is the expected
/// revision (empty: write without the fence, used only when the state key does
/// not exist yet), `ARGV[2]` the new state JSON (already carrying
/// `expected + 1`), `ARGV[3]` the lock token the caller holds (the lock value as lowercase hex), and `ARGV[k + 1]`
/// the value for `KEYS[k]`: JSON to store, or empty to delete the key.
/// Returns `{-1, ''}` when the lock is not held under `ARGV[3]` (checked
/// first: a holder whose lock expired writes nothing), `{0, current}` on a
/// fence mismatch, `{0, ''}` when the state key is absent under a fence (the
/// room is gone), and `{1, new}` on success.
pub(crate) const ROOM_STATE_CAS_SCRIPT: &str = r"
local held = redis.call('GET', KEYS[2])
local function hex(s) return (string.gsub(s, '.', function(c) return string.format('%02x', string.byte(c)) end)) end
if not held or hex(held) ~= ARGV[3] then return {-1, ''} end
local cur = redis.call('GET', KEYS[1])
if ARGV[1] ~= '' then
  if not cur then return {0, ''} end
  local ok, curj = pcall(cjson.decode, cur)
  if not ok or type(curj) ~= 'table' then return {0, cur} end
  local rev = tonumber(curj['revision']) or 0
  if rev ~= tonumber(ARGV[1]) then return {0, cur} end
end
redis.call('SET', KEYS[1], ARGV[2])
for k = 3, #KEYS do
  local value = ARGV[k + 1]
  if value == '' then
    redis.call('DEL', KEYS[k])
  else
    redis.call('SET', KEYS[k], value)
  end
end
return {1, ARGV[2]}
";

/// Errors from room-record persistence.
#[derive(Debug, Error)]
pub enum RoomStoreError {
    /// The underlying Valkey command failed.
    #[error(transparent)]
    Store(#[from] crate::valkey::StoreError),
    /// The stored JSON did not serialize or parse.
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

impl From<crate::sql::SqlStoreError> for RoomStoreError {
    fn from(err: crate::sql::SqlStoreError) -> Self {
        match err {
            crate::sql::SqlStoreError::Valkey(err) => Self::Store(err),
            crate::sql::SqlStoreError::Json(err) => Self::Json(err),
            other => Self::Store(crate::valkey::StoreError::client_detail(
                "room record",
                other.to_string(),
            )),
        }
    }
}

/// Outcome of a room-record compare-and-set.
#[derive(Debug)]
pub enum CasOutcome {
    /// The expected revision matched; carries the stored record back.
    Applied(RoomState),
    /// Another writer won; carries the current record when it parses.
    Conflict(Option<RoomState>),
    /// The durable row is absent (deleted between the read and the CAS).
    Missing,
}

/// Outcome of [`LiveRoomsRepo::update_locked`](crate::repos::LiveRoomsRepo::update_locked):
/// the mutation ran against the record read under the room's commit lock.
#[derive(Debug)]
pub enum LockedUpdate<T, E> {
    /// Stored (or unchanged): the saved record and the mutation's value.
    Applied(Box<bakawatch_schema::room::RoomState>, T),
    /// The room has no durable row.
    NotFound,
    /// The mutation refused the write; nothing was stored.
    Refused(E),
    /// The fence or the lock moved before the commit (only when a holder's
    /// lock expired). Nothing was stored; the caller may run the mutation again.
    Conflict,
    /// The room's commit lock stayed busy for the whole wait. Nothing was stored.
    Busy,
}
