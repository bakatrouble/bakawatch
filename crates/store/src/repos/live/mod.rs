//! The live room record repo: the engine's room state. The durable half is
//! in SQL, the ephemeral half and the resolved items are in Valkey. This
//! module owns the reads, the publish, and the identity hashes; the fenced
//! commit is in [`cas`], the slug claim and rename in [`slug`], and the
//! delete sweeps in [`sweep`].

use bakawatch_schema::room::RoomState;
use bakawatch_schema::room::split::{EphemeralRoom, split};

use crate::media::RoomCheckError;
use crate::room_state::{CasOutcome, RoomStoreError};

use crate::repos::room_record::{ephemeral_load, ephemeral_put, load_states};
use crate::sql::SqlStore;
use crate::valkey::{self, StoreError, keys};

mod cas;
mod preview;
mod slug;
mod sweep;

/// Live room record repo: the durable half in SQL, the ephemeral half and
/// the resolved items in Valkey, merged into one [`RoomState`] for the engine.
#[derive(Clone, Debug)]
pub struct LiveRoomsRepo {
    pub(crate) sql: SqlStore,
    pub(crate) cache: valkey::Store,
}

impl LiveRoomsRepo {
    pub(crate) fn new(sql: SqlStore, cache: valkey::Store) -> Self {
        Self { sql, cache }
    }

    /// The merged room record, or `None` when the room has no durable row.
    ///
    /// # Errors
    ///
    /// A SQL or Valkey failure, or a record that does not parse.
    pub async fn get_state(&self, room_id: &str) -> Result<Option<RoomState>, RoomStoreError> {
        let Some(row) = self.sql.load_durable_room(room_id).await? else {
            return Ok(None);
        };
        Ok(load_states(Some(&self.cache), vec![row]).await?.pop())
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
            let stored = ephemeral_load(&self.cache, &state.room_id).await?;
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
        let parts = split(state);
        if !self.sql.insert_durable(&parts.durable).await? {
            return Err(RoomStoreError::Store(StoreError::client_detail(
                "room record",
                "room row appeared concurrently",
            )));
        }
        let mut ephemeral: EphemeralRoom = parts.ephemeral;
        ephemeral.revision = 1;
        ephemeral_put(&self.cache, &state.room_id, &ephemeral).await?;
        for item in &parts.durable.playlist {
            let Some(resolved) = parts.resolved.get(&item.id) else {
                continue;
            };
            let json = crate::repos::room_record::encode_resolved(resolved, &item.source_kind)?;
            if !json.is_empty() {
                self.cache
                    .set(&keys::room_resolved(&state.room_id, &item.id), &json)
                    .await?;
            }
        }
        let saved = bakawatch_schema::room::split::merge(parts.durable, ephemeral, &parts.resolved);
        self.publish(&saved).await;
        Ok(())
    }

    /// Best-effort publish of the merged snapshot on the room channel.
    pub async fn publish(&self, state: &RoomState) {
        let payload = crate::publish::state_publish_payload(state);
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
