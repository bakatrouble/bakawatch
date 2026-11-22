//! The live room record: the engine's room state, its CAS, its identity
//! hashes, and the slug claim, all in Valkey. The realtime seams are
//! implemented here.

use bakasync_domain::state::RoomState;

use crate::media::model::RoomCheckError;
use crate::media::seams::RoomExists;
use crate::room_state::{CasOutcome, RoomStoreError};
use crate::seams::{DeleteStore, PlaylistAuthStore, ReclaimRoomStore, SaveRoomState};
use crate::sql::SqlStoreError;
use crate::valkey::{self, StoreError, keys};

/// Live room record repo, ephemeral in Valkey.
#[derive(Clone, Debug)]
pub struct LiveRooms {
    cache: valkey::Store,
}

impl LiveRooms {
    pub(crate) fn new(cache: valkey::Store) -> Self {
        Self { cache }
    }

    /// The live room record, or `None` when the room is unknown.
    ///
    /// # Errors
    ///
    /// A Valkey failure, or a stored record that does not parse.
    pub async fn get_state(&self, room_id: &str) -> Result<Option<RoomState>, RoomStoreError> {
        self.cache.get_room_state(room_id).await
    }

    /// Persist the whole record and publish it on the room's state channel.
    ///
    /// # Errors
    ///
    /// A Valkey or serialization failure.
    pub async fn put_state(&self, state: &RoomState) -> Result<(), RoomStoreError> {
        self.cache.put_room_state(state).await
    }

    /// Store `next` only when the stored revision still equals `expected`.
    ///
    /// # Errors
    ///
    /// A Valkey or serialization failure.
    pub async fn cas_state(
        &self,
        room_id: &str,
        expected: u64,
        next: RoomState,
    ) -> Result<CasOutcome, RoomStoreError> {
        self.cache.cas_room_state(room_id, expected, next).await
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
        self.cache.claim_room_slug(slug, state_json).await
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

    /// Move the live record to a new slug (the Valkey half of a rename; the
    /// SQL registry moves separately through [`super::Rooms`]).
    ///
    /// # Errors
    ///
    /// A Valkey failure.
    pub async fn rename_record(
        &self,
        old_slug: &str,
        new_slug: &str,
        now_ms: i64,
    ) -> Result<crate::repos::rooms::RenameOutcome, StoreError> {
        crate::repos::rooms::RoomRegistry::rename_room(&self.cache, old_slug, new_slug, now_ms)
            .await
    }

    /// Free a slug: drop it from `room:index` and delete its state record.
    ///
    /// # Errors
    ///
    /// A Valkey failure.
    pub async fn release_slug(&self, slug: &str) -> Result<(), StoreError> {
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
