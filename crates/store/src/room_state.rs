//! Room-record persistence bits shared by both halves: the error and CAS
//! outcome types every record path reports through, and the revision CAS
//! script the ephemeral half runs.
//!
//! The storage itself lives in the store's room-record module: the durable
//! half in SQL, the ephemeral half in the `room:{id}:state` Valkey key.
//! Nothing here touches an inner handle.

use bakawatch_schema::room::RoomState;
use thiserror::Error;

/// Atomically replaces the ephemeral half in `room:{id}:state` only when its
/// `revision` still matches: `KEYS[1]` is the room state key, `ARGV[1]` the
/// expected revision, `ARGV[2]` the new JSON (already carrying
/// `expected + 1`). Returns `{1, new}` on match, `{0, current}` on mismatch,
/// `{0, ''}` when absent.
pub(crate) const ROOM_STATE_CAS_SCRIPT: &str = r"
local cur = redis.call('GET', KEYS[1])
if not cur then return {0, ''} end
local ok, curj = pcall(cjson.decode, cur)
if not ok or type(curj) ~= 'table' then return {0, cur} end
local rev = tonumber(curj['revision']) or 0
if rev ~= tonumber(ARGV[1]) then return {0, cur} end
redis.call('SET', KEYS[1], ARGV[2])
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
