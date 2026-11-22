//! Room-state persistence on top of the Valkey [`Store`](crate::valkey::Store).
//!
//! The inherent `impl Store` block lives here because inherent impls must
//! live in the type's defining crate. The CAS seam helpers
//! (`room_state_update`), the pub/sub envelope decoder, and the
//! `SaveRoomState` trait live in `bakasync-ws`; the error and outcome
//! types are re-exported from there (`realtime::store`).

use thiserror::Error;

use bakasync_domain::state::{RoomState, state_publish_payload};

use crate::valkey::{Store, keys};

/// Atomically stores `room:{id}:state` only when its `revision` still
/// matches: `KEYS[1]` is the room state key, `ARGV[1]` the expected revision,
/// `ARGV[2]` the new JSON (already carrying `expected + 1`). Returns
/// `{1, new}` on match, `{0, current}` on mismatch, `{0, ''}` when absent.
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

/// Errors from room-state persistence.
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

/// Outcome of [`Store::cas_room_state`].
#[derive(Debug)]
pub enum CasOutcome {
    /// The expected revision matched; carries the stored record back.
    Applied(RoomState),
    /// Another writer won; carries the current record when it parses.
    Conflict(Option<RoomState>),
    /// The key is absent (deleted between the read and the CAS).
    Missing,
}

impl Store {
    /// Load the persisted room state, or `None` when the room is unknown.
    /// A present-but-corrupt record surfaces [`RoomStoreError::Json`].
    pub async fn get_room_state(&self, room_id: &str) -> Result<Option<RoomState>, RoomStoreError> {
        let raw: Option<String> = self.get(&keys::room_state(room_id)).await?;
        raw.map(|json| serde_json::from_str(&json).map_err(RoomStoreError::from))
            .transpose()
    }

    /// Persist the whole room state JSON with one `SET` (atomic, no TTL).
    /// Publishes the new record on `room:{id}:state`; a publish failure
    /// warns but never fails the write.
    pub async fn put_room_state(&self, state: &RoomState) -> Result<(), RoomStoreError> {
        let json = serde_json::to_string(state)?;
        self.set(&keys::room_state(&state.room_id), &json).await?;
        Self::publish_best_effort(self, &state.room_id, state).await;
        Ok(())
    }

    /// Best-effort room-state publish: warn, never error.
    async fn publish_best_effort(&self, room_id: &str, state: &RoomState) {
        let payload = state_publish_payload(state);
        if let Err(err) = self.publish(&keys::room_state(room_id), &payload).await {
            tracing::warn!(room = %bakasync_domain::redact::redact("roomId", room_id), %err, "room state publish failed");
        }
    }

    /// Compare-and-set the room record: stores `next` only when the stored
    /// `revision` still equals `expected_revision` (one atomic `EVAL`).
    /// [`CasOutcome::Applied`] hands the stored record back; the conflict
    /// arm carries the current record when it parses. Takes `next` by value
    /// so the retry seam needs no borrowed-across-await closures.
    pub async fn cas_room_state(
        &self,
        room_id: &str,
        expected_revision: u64,
        next: RoomState,
    ) -> Result<CasOutcome, RoomStoreError> {
        let key = keys::room_state(room_id);
        let json = serde_json::to_string(&next)?;
        let expected = expected_revision.to_string();
        let (applied, current): (i32, String) = self
            .eval(
                ROOM_STATE_CAS_SCRIPT,
                &[key.as_str()],
                &[expected.as_str(), json.as_str()],
            )
            .await?;
        if applied == 1 {
            Self::publish_best_effort(self, room_id, &next).await;
            return Ok(CasOutcome::Applied(next));
        }
        if current.is_empty() {
            return Ok(CasOutcome::Missing);
        }
        Ok(CasOutcome::Conflict(serde_json::from_str(&current).ok()))
    }
}
