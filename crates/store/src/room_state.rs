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
/// resolved keys in one step, fenced on the room state revision.
/// `KEYS[1]` is the room state key and `KEYS[k]` (k >= 2) one resolved-item
/// key. `ARGV[1]` is the expected revision (empty: write without the fence,
/// used only when the state key does not exist yet), `ARGV[2]` the new state
/// JSON (already carrying `expected + 1`), and `ARGV[k + 1]` the value for
/// `KEYS[k]`: JSON to store, or empty to delete the key. Returns `{1, new}`
/// on match, `{0, current}` on mismatch, `{0, ''}` when the state key is
/// absent under a fence (the room is gone, so no item key is written).
pub(crate) const ROOM_STATE_CAS_SCRIPT: &str = r"
local cur = redis.call('GET', KEYS[1])
if ARGV[1] ~= '' then
  if not cur then return {0, ''} end
  local ok, curj = pcall(cjson.decode, cur)
  if not ok or type(curj) ~= 'table' then return {0, cur} end
  local rev = tonumber(curj['revision']) or 0
  if rev ~= tonumber(ARGV[1]) then return {0, cur} end
end
redis.call('SET', KEYS[1], ARGV[2])
for k = 2, #KEYS do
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
