//! The live room record repo: the engine's room state. The durable half is
//! in SQL, the ephemeral half and the resolved items are in Valkey. This
//! module owns the reads, the publish, and the identity hashes; the fenced
//! commit is in `cas`, the slug claim and rename in `slug`, and the
//! delete sweeps in `sweep`. The record's error and CAS outcome types
//! ([`RoomStoreError`], [`CasOutcome`], [`LockedUpdate`]) and the publish
//! payload encoder ([`publish`]) sit here with the repo.

use bakawatch_schema::room::RoomState;
use bakawatch_schema::room::split::EphemeralRoom;
use thiserror::Error;

use crate::repos::media::RoomCheckError;
use crate::repos::room_record::load_states;
use crate::sql::SqlStore;
use crate::valkey::{self, StoreError, keys};
use bakawatch_schema::room::SplitRoom;

mod cas;
mod lock;
mod preview;
pub mod publish;
mod slug;
mod sweep;

/// Live room record repo: the durable half in SQL, the ephemeral half and
/// the resolved items in Valkey, merged into one [`RoomState`] for the engine.
#[derive(Clone, Debug)]
pub struct LiveRoomsRepo {
    pub(crate) sql: SqlStore,
    pub(crate) cache: valkey::Store,
    /// Redlock manager for the per-room commit lock (`lock.rs`).
    pub(crate) locks: rslock::LockManager,
}

/// Reads of the merged record before [`LiveRoomsRepo::get_state`] gives up on
/// a read that a commit kept interleaving with.
const GET_STATE_ATTEMPTS: usize = 8;

impl LiveRoomsRepo {
    pub(crate) fn new(sql: SqlStore, cache: valkey::Store) -> Self {
        let locks = cache.lock_manager();
        Self { sql, cache, locks }
    }

    /// The merged room record, or `None` when the room has no durable row.
    ///
    /// # Errors
    ///
    /// A SQL or Valkey failure, or a record that does not parse.
    pub async fn get_state(&self, room_id: &str) -> Result<Option<RoomState>, RoomStoreError> {
        self.get_state_after_row(room_id, || async {}).await
    }

    /// [`Self::get_state`] with a hook that runs after each durable-row read,
    /// before the fence is re-read. A test seam: it lets a test commit between
    /// the two reads and check that the read retries.
    ///
    /// # Errors
    ///
    /// As [`Self::get_state`].
    #[doc(hidden)]
    pub async fn get_state_after_row<F, Fut>(
        &self,
        room_id: &str,
        mut after_row: F,
    ) -> Result<Option<RoomState>, RoomStoreError>
    where
        F: FnMut() -> Fut,
        Fut: std::future::Future<Output = ()>,
    {
        // The durable row (SQL) and the ephemeral half (Valkey) are two reads.
        // A commit between them can pair the old row with the new fence, and
        // a caller that builds its write on that pair would undo the commit.
        // The fence is read before and after the row: an unchanged fence means
        // no commit landed in between. A moved fence retries the read.
        for _ in 0..GET_STATE_ATTEMPTS {
            let before = self.cache.fence_of(room_id).await?;
            let Some(row) = self.sql.load_durable_room(room_id).await? else {
                return Ok(None);
            };
            after_row().await;
            let state = load_states(Some(&self.cache), vec![row]).await?.pop();
            if self.cache.fence_of(room_id).await? == before {
                return Ok(state);
            }
        }
        Err(RoomStoreError::Store(StoreError::client_detail(
            "room record",
            "read raced a commit on every attempt",
        )))
    }

    /// Persist the record: the durable half, the ephemeral half, and the
    /// resolved items, through the same fenced commit as [`Self::cas_state`].
    /// A room without a durable row is created.
    ///
    /// # Errors
    ///
    /// A SQL, Valkey, or serialization failure, or a lost concurrent write.
    pub async fn put_state(&self, state: &RoomState) -> Result<(), RoomStoreError> {
        if self.sql.load_durable_room(&state.room_id).await?.is_some() {
            let stored = self.cache.ephemeral_load(&state.room_id).await?;
            let current = stored.map_or(0, |live| live.revision);
            return match self
                .cas_state(&state.room_id, current, state.clone())
                .await?
            {
                CasOutcome::Applied(_) => Ok(()),
                CasOutcome::Conflict(_) | CasOutcome::Missing => Err(RoomStoreError::Store(
                    StoreError::client_detail("room record", "put lost to a concurrent writer"),
                )),
            };
        }
        let parts = SplitRoom::from(state);
        if !self.sql.insert_durable(&parts.durable).await? {
            return Err(RoomStoreError::Store(StoreError::client_detail(
                "room record",
                "room row appeared concurrently",
            )));
        }
        let mut ephemeral: EphemeralRoom = parts.ephemeral;
        ephemeral.revision = 1;
        self.cache.ephemeral_put(&state.room_id, &ephemeral).await?;
        for item in &parts.durable.playlist {
            let Some(resolved) = parts.resolved.get(&item.id) else {
                continue;
            };
            let json = crate::repos::room_record::encode_resolved(resolved, item.source_kind)?;
            if !json.is_empty() {
                self.cache
                    .set(&keys::room_resolved(&state.room_id, &item.id), &json)
                    .await?;
            }
        }
        let saved =
            bakawatch_schema::room::RoomState::merge(parts.durable, ephemeral, &parts.resolved);
        self.publish(&saved).await;
        Ok(())
    }

    /// Best-effort publish of the merged snapshot on the room channel.
    pub async fn publish(&self, state: &RoomState) {
        let payload = crate::repos::live::publish::state_publish_payload(state);
        if let Err(err) = self
            .cache
            .publish(&keys::room_state(&state.room_id), &payload)
            .await
        {
            tracing::warn!(room = %bakawatch_telemetry::redact::redact("roomId", &state.room_id), %err, "room state publish failed");
        }
    }

    /// Subscribe to one room's state channel (the cache's invalidation
    /// feed). The channel name carries the cache's key prefix.
    ///
    /// # Errors
    ///
    /// A Valkey connection or subscribe failure.
    pub async fn subscribe_room_state(
        &self,
        room_id: &str,
    ) -> Result<redis::aio::PubSub, StoreError> {
        let mut pubsub = self.cache.state_pubsub().await?;
        pubsub
            .subscribe(self.cache.prefixed(&keys::room_state(room_id)))
            .await?;
        Ok(pubsub)
    }

    /// Store the identity hash for `(room, user)`.
    ///
    /// # Errors
    ///
    /// A Valkey failure.
    pub async fn set_identity_hash(
        &self,
        room_id: &str,
        user_id: &str,
        hash: &str,
    ) -> Result<(), StoreError> {
        self.cache
            .hset(&keys::room_identity(room_id), user_id, hash)
            .await
    }

    /// The stored identity hash for `(room, user)`.
    ///
    /// # Errors
    ///
    /// A Valkey failure.
    pub async fn identity_hash(
        &self,
        room_id: &str,
        user_id: &str,
    ) -> Result<Option<String>, StoreError> {
        self.cache.room_identity_hash(room_id, user_id).await
    }

    pub async fn room_exists(&self, room_id: &str) -> Result<bool, RoomCheckError> {
        Ok(self
            .cache
            .get(&keys::room_state(room_id))
            .await
            .map_err(RoomCheckError::from)?
            .is_some())
    }
}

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

impl From<RoomStoreError> for crate::sql::SqlStoreError {
    fn from(err: RoomStoreError) -> Self {
        match err {
            RoomStoreError::Store(err) => Self::Valkey(err),
            RoomStoreError::Json(err) => Self::Json(err),
        }
    }
}

impl valkey::Store {
    /// The ephemeral fence of `room_id` (`0` when the half is absent, as the CAS
    /// reads it).
    async fn fence_of(&self, room_id: &str) -> Result<u64, RoomStoreError> {
        Ok(self
            .ephemeral_load(room_id)
            .await?
            .map_or(0, |live| live.revision))
    }
}
