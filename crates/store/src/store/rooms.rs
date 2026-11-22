//! Room repo: the registry (SQL) and the live room record with its key
//! sweeps (Valkey), behind the realtime seams.

use bakasync_domain::state::RoomState;

use super::Rooms;
use crate::seams::{DeleteStore, PlaylistAuthStore, ReclaimRoomStore, SaveRoomState};
use crate::sql::SqlStoreError;
use crate::valkey;

impl Rooms {
    /// The raw JSON of a stored playlist preview, or `None` when expired or
    /// unknown. Decoding is the caller's job.
    ///
    /// # Errors
    ///
    /// Returns the Valkey failure.
    pub async fn preview_json(&self, preview_id: &str) -> Result<Option<String>, SqlStoreError> {
        Ok(self
            .cache
            .get(&valkey::keys::playlist_preview(preview_id))
            .await?)
    }
}

impl DeleteStore for Rooms {
    type Error = SqlStoreError;

    async fn load_state(&self, room_id: &str) -> Result<Option<RoomState>, Self::Error> {
        Ok(self.cache.get_room_state(room_id).await?)
    }

    async fn identity_hash(
        &self,
        room_id: &str,
        user_id: &str,
    ) -> Result<Option<String>, Self::Error> {
        Ok(self.cache.room_identity_hash(room_id, user_id).await?)
    }

    async fn take_room_previews(&self, room_id: &str) -> Result<Vec<String>, Self::Error> {
        Ok(self.cache.sweep_room_previews(room_id).await?)
    }

    async fn take_room_media(&self, room_id: &str) -> Result<Vec<String>, Self::Error> {
        Ok(self.cache.sweep_room_media(room_id).await?)
    }

    async fn delete_keys(&self, room_keys: &[String]) -> Result<(), Self::Error> {
        for key in room_keys {
            self.cache.del(key).await?;
        }
        Ok(())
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

impl PlaylistAuthStore for Rooms {
    type Error = SqlStoreError;

    async fn load_state(&self, room_id: &str) -> Result<Option<RoomState>, Self::Error> {
        Ok(self.cache.get_room_state(room_id).await?)
    }

    async fn identity_hash(
        &self,
        room_id: &str,
        user_id: &str,
    ) -> Result<Option<String>, Self::Error> {
        Ok(self.cache.room_identity_hash(room_id, user_id).await?)
    }
}

impl SaveRoomState for Rooms {
    type Error = SqlStoreError;

    async fn save_room_state(&self, state: &RoomState) -> Result<(), Self::Error> {
        Ok(self.cache.put_room_state(state).await?)
    }
}

impl ReclaimRoomStore for Rooms {
    type Error = SqlStoreError;

    async fn load_room(&self, room_id: &str) -> Result<Option<RoomState>, Self::Error> {
        Ok(self.cache.get_room_state(room_id).await?)
    }

    async fn save_room(&self, state: &RoomState) -> Result<(), Self::Error> {
        Ok(self.cache.put_room_state(state).await?)
    }
}
