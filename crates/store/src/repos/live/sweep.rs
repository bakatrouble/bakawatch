//! Delete sweeps: move a room's leftover key families out of the cache.

use super::LiveRoomsRepo;
use crate::sql::SqlStoreError;
use crate::valkey::StoreError;

impl LiveRoomsRepo {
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

    pub async fn take_room_previews(&self, room_id: &str) -> Result<Vec<String>, SqlStoreError> {
        Ok(self.cache.sweep_room_previews(room_id).await?)
    }

    pub async fn take_room_media(&self, room_id: &str) -> Result<Vec<String>, SqlStoreError> {
        Ok(self.cache.sweep_room_media(room_id).await?)
    }

    pub async fn remove_from_index(
        &self,
        room_id: &str,
        owner: Option<&str>,
    ) -> Result<(), SqlStoreError> {
        Ok(self.cache.remove_room_from_index(room_id, owner).await?)
    }

    pub async fn remove_from_pending(&self, room_id: &str) -> Result<(), SqlStoreError> {
        Ok(self.cache.remove_room_from_pending(room_id).await?)
    }

    /// Queue a room for owner succession at `deadline_ms`.
    ///
    /// # Errors
    ///
    /// A Valkey failure.
    pub async fn mark_pending_prune(
        &self,
        room_id: &str,
        deadline_ms: i64,
    ) -> Result<(), StoreError> {
        self.cache
            .mark_room_pending_prune(room_id, deadline_ms)
            .await
    }

    /// Queued rooms whose deadline is at or before `now_ms`, at most `limit`.
    ///
    /// # Errors
    ///
    /// A Valkey failure.
    pub async fn pending_prunes_due(
        &self,
        now_ms: i64,
        limit: usize,
    ) -> Result<Vec<String>, StoreError> {
        self.cache.pending_prunes_due(now_ms, limit).await
    }
}
