//! The live room record repo: the engine's room state — durable half in
//! SQL, ephemeral half in Valkey — with its CAS, its identity hashes, the
//! slug claim, rename, and the delete sweeps. The realtime seams are
//! implemented here.

use bakasync_schema::room::RoomState;

use crate::media::model::RoomCheckError;
use crate::media::seams::RoomExists;
use crate::room_state::{CasOutcome, RoomStoreError};
use crate::seams::{DeleteStore, PlaylistAuthStore, ReclaimRoomStore, SaveRoomState};
use crate::sql::{SqlStore, SqlStoreError};
use crate::store::room_record::{
    durable_cas, durable_insert, durable_load, durable_remove, ephemeral_cas, ephemeral_load,
    ephemeral_put, merged,
};
use crate::valkey::{self, StoreError, keys};

/// Live room record repo: the durable half in SQL, the ephemeral half in
/// Valkey, merged into one [`RoomState`] for the engine.
#[derive(Clone, Debug)]
pub struct LiveRooms {
    sql: SqlStore,
    cache: valkey::Store,
}

impl LiveRooms {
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
        let (durable, mut ephemeral) = bakasync_domain::state_split::split(&state);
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
        let mut saved = bakasync_domain::state_split::merge(durable, ephemeral);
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
        let (durable, mut ephemeral) = bakasync_domain::state_split::split(&next);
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
        let mut saved = bakasync_domain::state_split::merge(durable, ephemeral);
        saved.revision = expected.saturating_add(1);
        self.publish(&saved).await;
        Ok(CasOutcome::Applied(saved))
    }

    /// Best-effort publish of the merged snapshot on the room channel.
    async fn publish(&self, state: &RoomState) {
        let payload = bakasync_domain::state::state_publish_payload(state);
        if let Err(err) = self
            .cache
            .publish(&keys::room_state(&state.room_id), &payload)
            .await
        {
            tracing::warn!(room = %bakasync_telemetry::redact::redact("roomId", &state.room_id), %err, "room state publish failed");
        }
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
        self.cache
            .hget(&keys::room_identity(room_id), user_id)
            .await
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

    /// Atomically claim `slug` with its first record. `true` when this
    /// caller won the slug.
    ///
    /// # Errors
    ///
    /// A Valkey failure.
    pub async fn claim_slug(&self, slug: &str, state_json: &str) -> Result<bool, StoreError> {
        self.claim_record(slug, state_json).await
    }

    /// Claim `slug` for a fresh record: the durable row is the exclusive
    /// claim (the unique slug), then the live half and the index follow.
    async fn claim_record(&self, slug: &str, state_json: &str) -> Result<bool, StoreError> {
        let state: RoomState = serde_json::from_str(state_json)
            .map_err(|err| StoreError::client_detail("room record", err.to_string()))?;
        let mut state = state;
        state.room_id = slug.to_owned();
        let (durable, ephemeral) = bakasync_domain::state_split::split(&state);
        if !durable_insert(self.sql.db(), &durable, ephemeral.empty_since_ms)
            .await
            .map_err(|err| map_sql(&err))?
        {
            return Ok(false);
        }
        let ephemeral_json = serde_json::to_string(&ephemeral)
            .map_err(|err| StoreError::client_detail("room live record", err.to_string()))?;
        if let Err(err) = self
            .cache
            .set(&keys::room_state(slug), &ephemeral_json)
            .await
        {
            let _ = durable_remove(self.sql.db(), slug).await;
            return Err(err);
        }
        if let Err(err) = self.cache.sadd_member(keys::room_index(), slug).await {
            let _ = durable_remove(self.sql.db(), slug).await;
            let _ = self.cache.del(&keys::room_state(slug)).await;
            return Err(err);
        }
        Ok(true)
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

    /// The raw JSON of a stored playlist preview, or `None` when expired or
    /// unknown. Decoding is the caller's job.
    ///
    /// # Errors
    ///
    /// A Valkey failure.
    pub async fn preview_json(&self, preview_id: &str) -> Result<Option<String>, StoreError> {
        self.cache.get(&keys::playlist_preview(preview_id)).await
    }

    /// Move the room's Valkey key families to a new slug (the durable row
    /// moves separately through [`super::Rooms`]).
    ///
    /// # Errors
    ///
    /// A Valkey failure.
    pub async fn rename_record(&self, old_slug: &str, new_slug: &str) -> Result<(), StoreError> {
        let _: i64 = self
            .cache
            .eval(
                crate::valkey::scripts::RENAME_LIVE_KEYS_SCRIPT,
                &[
                    keys::room_state(old_slug).as_str(),
                    keys::room_state(new_slug).as_str(),
                    keys::room_identity(old_slug).as_str(),
                    keys::room_identity(new_slug).as_str(),
                    keys::room_pending_prunes(),
                    keys::playlist_room_previews(old_slug).as_str(),
                    keys::playlist_room_previews(new_slug).as_str(),
                    keys::local_media_room_ids(old_slug).as_str(),
                    keys::local_media_room_ids(new_slug).as_str(),
                    keys::viewer_room_members(old_slug).as_str(),
                    keys::viewer_room_members(new_slug).as_str(),
                ],
                &[old_slug, new_slug],
            )
            .await?;
        // Relocate the per-viewer capability keys the viewer index names.
        let members: Vec<String> = self
            .cache
            .smembers(&keys::viewer_room_members(new_slug))
            .await?;
        for user_id in members {
            let old_key = format!("viewer:{old_slug}:{user_id}");
            let new_key = format!("viewer:{new_slug}:{user_id}");
            if let Some(cap) = self.cache.get(&old_key).await? {
                self.cache.set(&new_key, &cap).await?;
                self.cache.del(&old_key).await?;
            }
        }
        Ok(())
    }

    /// Free a slug: drop it from `room:index` and delete its state record.
    ///
    /// # Errors
    ///
    /// A Valkey failure.
    pub async fn release_slug(&self, slug: &str) -> Result<(), StoreError> {
        durable_remove(self.sql.db(), slug)
            .await
            .map_err(|err| map_sql(&err))?;
        self.cache.release_room_slug(slug).await
    }

    /// Store a playlist preview and index it under its room.
    ///
    /// # Errors
    ///
    /// A Valkey failure.
    pub async fn preview_put_indexed(
        &self,
        preview_id: &str,
        room_id: &str,
        value: &str,
        ttl_secs: u64,
    ) -> Result<(), StoreError> {
        self.cache
            .preview_put_indexed(preview_id, room_id, value, ttl_secs)
            .await
    }

    /// Read a raw key from the cache (playlist preview records).
    ///
    /// # Errors
    ///
    /// A Valkey failure.
    pub async fn preview_get(&self, key: &str) -> Result<Option<String>, StoreError> {
        self.cache.get(key).await
    }

    /// Whether `slug` is currently in the room index.
    ///
    /// # Errors
    ///
    /// A Valkey failure.
    pub async fn slug_indexed(&self, slug: &str) -> Result<bool, StoreError> {
        self.cache
            .set_contains(crate::valkey::keys::room_index(), slug)
            .await
    }

    /// Delete keys; absent keys are ignored.
    ///
    /// # Errors
    ///
    /// A Valkey failure.
    pub async fn delete_keys(&self, room_keys: &[String]) -> Result<(), StoreError> {
        for key in room_keys {
            self.cache.del(key).await?;
        }
        Ok(())
    }
}

impl DeleteStore for LiveRooms {
    type Error = SqlStoreError;

    async fn load_state(&self, room_id: &str) -> Result<Option<RoomState>, Self::Error> {
        Ok(self.get_state(room_id).await?)
    }

    async fn identity_hash(
        &self,
        room_id: &str,
        user_id: &str,
    ) -> Result<Option<String>, Self::Error> {
        Ok(LiveRooms::identity_hash(self, room_id, user_id).await?)
    }

    async fn take_room_previews(&self, room_id: &str) -> Result<Vec<String>, Self::Error> {
        Ok(self.cache.sweep_room_previews(room_id).await?)
    }

    async fn take_room_media(&self, room_id: &str) -> Result<Vec<String>, Self::Error> {
        Ok(self.cache.sweep_room_media(room_id).await?)
    }

    async fn delete_keys(&self, room_keys: &[String]) -> Result<(), Self::Error> {
        Ok(LiveRooms::delete_keys(self, room_keys).await?)
    }

    async fn remove_from_index(
        &self,
        room_id: &str,
        owner: Option<&str>,
    ) -> Result<(), Self::Error> {
        Ok(self.cache.remove_room_from_index(room_id, owner).await?)
    }

    async fn remove_from_pending(&self, room_id: &str) -> Result<(), Self::Error> {
        Ok(self.cache.remove_room_from_pending(room_id).await?)
    }
}

impl PlaylistAuthStore for LiveRooms {
    type Error = SqlStoreError;

    async fn load_state(&self, room_id: &str) -> Result<Option<RoomState>, Self::Error> {
        Ok(self.get_state(room_id).await?)
    }

    async fn identity_hash(
        &self,
        room_id: &str,
        user_id: &str,
    ) -> Result<Option<String>, Self::Error> {
        Ok(LiveRooms::identity_hash(self, room_id, user_id).await?)
    }
}

impl SaveRoomState for LiveRooms {
    type Error = SqlStoreError;

    async fn save_room_state(&self, state: &RoomState) -> Result<(), Self::Error> {
        Ok(self.put_state(state).await?)
    }
}

impl ReclaimRoomStore for LiveRooms {
    type Error = SqlStoreError;

    async fn load_room(&self, room_id: &str) -> Result<Option<RoomState>, Self::Error> {
        Ok(self.get_state(room_id).await?)
    }

    async fn save_room(&self, state: &RoomState) -> Result<(), Self::Error> {
        Ok(self.put_state(state).await?)
    }
}

impl RoomExists for LiveRooms {
    async fn room_exists(&self, room_id: &str) -> Result<bool, RoomCheckError> {
        Ok(self
            .cache
            .get(&keys::room_state(room_id))
            .await
            .map_err(RoomCheckError::from)?
            .is_some())
    }
}

/// SQL failures surface as store errors on the Valkey-facing claim path.
fn map_sql(err: &SqlStoreError) -> StoreError {
    StoreError::client_detail("room record", err.to_string())
}
