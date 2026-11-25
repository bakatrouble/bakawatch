//! The live room record repo: the engine's room state — durable half in
//! SQL, ephemeral half in Valkey — with its CAS, its identity hashes, the
//! slug claim, rename, and the delete sweeps. The realtime seams are
//! implemented here.
//!
//! The slug, preview, and sweep command families live in [`slug`],
//! [`preview`], and [`sweep`].

use bakawatch_schema::room::RoomState;

use crate::media::RoomCheckError;
use crate::room_state::{CasOutcome, RoomStoreError};

use crate::repos::room_record::{
    durable_cas, durable_insert, durable_load, ephemeral_cas, ephemeral_load, ephemeral_put, merged,
};
use crate::sql::SqlStore;
use crate::valkey::{self, StoreError, keys};

mod preview;
mod slug;
mod sweep;

/// Live room record repo: the durable half in SQL, the ephemeral half in
/// Valkey, merged into one [`RoomState`] for the engine.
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
        let Some(row) = durable_load(self.sql.db(), room_id).await? else {
            return Ok(None);
        };
        let ephemeral = ephemeral_load(&self.cache, room_id).await?;
        Ok(Some(merged(row.record, ephemeral)))
    }

    /// Persist the record: write whichever half changed and publish the
    /// merged snapshot on the room's state channel.
    ///
    /// # Errors
    ///
    /// A SQL, Valkey, or serialization failure.
    pub async fn put_state(&self, state: &RoomState) -> Result<(), RoomStoreError> {
        let (durable, mut ephemeral) = bakawatch_schema::room::split::split(state);
        let durable_changed = match durable_load(self.sql.db(), &state.room_id).await? {
            Some(current) if current.record == durable => false,
            Some(current) => {
                if !durable_cas(self.sql.db(), &durable, current.revision).await? {
                    return Err(RoomStoreError::Store(StoreError::client_detail(
                        "room record",
                        "durable write lost to a concurrent writer",
                    )));
                }
                true
            }
            None => {
                if !durable_insert(self.sql.db(), &durable, ephemeral.empty_since_ms).await? {
                    return Err(RoomStoreError::Store(StoreError::client_detail(
                        "room record",
                        "room row appeared concurrently",
                    )));
                }
                true
            }
        };
        let stored = ephemeral_load(&self.cache, &state.room_id).await?;
        let stored_revision = stored.as_ref().map_or(0, |live| live.revision);
        let ephemeral_changed = stored.as_ref().is_none_or(|live| {
            let mut probe = ephemeral.clone();
            probe.revision = live.revision;
            *live != probe
        });
        let changed = durable_changed || ephemeral_changed;
        let published_revision = if changed {
            let next_revision = stored_revision.saturating_add(1);
            ephemeral.revision = next_revision;
            match &stored {
                None => ephemeral_put(&self.cache, &state.room_id, &ephemeral).await?,
                Some(_) => {
                    if !ephemeral_cas(&self.cache, &state.room_id, stored_revision, &ephemeral)
                        .await?
                    {
                        return Err(RoomStoreError::Store(StoreError::client_detail(
                            "room live record",
                            "ephemeral write lost to a concurrent writer",
                        )));
                    }
                }
            }
            ephemeral.revision
        } else {
            stored_revision
        };
        let mut saved = bakawatch_schema::room::split::merge(durable, ephemeral);
        saved.revision = published_revision;
        self.publish(&saved).await;
        Ok(())
    }

    /// Store `next` only when the stored revision still equals `expected`.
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
        let Some(row) = durable_load(self.sql.db(), room_id).await? else {
            return Ok(CasOutcome::Missing);
        };
        let stored = ephemeral_load(&self.cache, room_id).await?;
        let current_revision = stored.as_ref().map_or(0, |live| live.revision);
        if current_revision != expected {
            return Ok(CasOutcome::Conflict(
                stored.map(|live| merged(row.record.clone(), Some(live))),
            ));
        }
        let (durable, mut ephemeral) = bakawatch_schema::room::split::split(&next);
        ephemeral.revision = expected.saturating_add(1);
        if durable != row.record && !durable_cas(self.sql.db(), &durable, row.revision).await? {
            let latest = durable_load(self.sql.db(), room_id).await?;
            return Ok(CasOutcome::Conflict(
                latest.map(|row| merged(row.record, stored.clone())),
            ));
        }
        let live_written = match &stored {
            None => {
                ephemeral_put(&self.cache, room_id, &ephemeral).await?;
                true
            }
            Some(_) => ephemeral_cas(&self.cache, room_id, expected, &ephemeral).await?,
        };
        if !live_written {
            let latest = ephemeral_load(&self.cache, room_id).await?;
            let record = durable_load(self.sql.db(), room_id)
                .await?
                .map_or(durable.clone(), |row| row.record);
            return Ok(CasOutcome::Conflict(Some(merged(record, latest))));
        }
        let mut saved = bakawatch_schema::room::split::merge(durable, ephemeral);
        saved.revision = expected.saturating_add(1);
        self.publish(&saved).await;
        Ok(CasOutcome::Applied(saved))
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
