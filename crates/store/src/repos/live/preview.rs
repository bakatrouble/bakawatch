//! Playlist preview records kept in the cache.

use super::LiveRoomsRepo;
use crate::valkey::{StoreError, keys};

impl LiveRoomsRepo {
    /// The raw JSON of a stored playlist preview, or `None` when expired or
    /// unknown. Decoding is the caller's job.
    ///
    /// # Errors
    ///
    /// A Valkey failure.
    pub async fn preview_json(&self, preview_id: &str) -> Result<Option<String>, StoreError> {
        self.cache.get(&keys::playlist_preview(preview_id)).await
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
}
