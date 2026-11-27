//! Playlist preview records kept in the cache.

use bakawatch_schema::shared::playlist::preview::PreviewRecord;

use super::LiveRoomsRepo;
use crate::valkey::{StoreError, keys};

impl LiveRoomsRepo {
    /// A stored playlist preview, or `None` when expired or unknown.
    ///
    /// # Errors
    ///
    /// A Valkey failure, or a stored value that does not decode.
    pub async fn preview_record(
        &self,
        preview_id: &str,
    ) -> Result<Option<PreviewRecord>, StoreError> {
        match self.cache.get(&keys::playlist_preview(preview_id)).await? {
            Some(raw) => crate::valkey::json_codec::decode(&raw, "playlist preview").map(Some),
            None => Ok(None),
        }
    }

    /// Store a playlist preview and index it under its room.
    ///
    /// # Errors
    ///
    /// A Valkey failure.
    pub async fn preview_put_indexed(
        &self,
        record: &PreviewRecord,
        ttl_secs: u64,
    ) -> Result<(), StoreError> {
        self.cache.preview_put_indexed(record, ttl_secs).await
    }
}
