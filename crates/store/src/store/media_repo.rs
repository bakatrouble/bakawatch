//! Media repo: local media meta and owner sets, media blocks, viewer
//! capabilities, and the yt-dlp negative cache. Ephemeral keys in Valkey;
//! each method is one command or one atomic script.

use base64::Engine as _;

use crate::media::model::{BlockError, LocalMediaMeta, MetaError, ViewerCapability, ViewerError};
use crate::media::seams::{BlockCache, MediaMetaStore, NegCacheBackend, ViewerStore};
use crate::valkey::{self, StoreError, keys};

/// Media repo over the Valkey cache.
#[derive(Clone, Debug)]
pub struct MediaCache {
    cache: valkey::Store,
}

impl MediaCache {
    pub(crate) fn new(cache: valkey::Store) -> Self {
        Self { cache }
    }
}

impl MediaMetaStore for MediaCache {
    async fn meta_get(&self, id: &str) -> Result<Option<LocalMediaMeta>, MetaError> {
        Ok(self
            .cache
            .get(&keys::local_media(id))
            .await?
            .and_then(|json| serde_json::from_str(&json).ok()))
    }

    async fn meta_put(&self, meta: &LocalMediaMeta) -> Result<(), MetaError> {
        let json =
            serde_json::to_string(meta).map_err(|e| MetaError::Unavailable(e.to_string()))?;
        self.cache
            .local_meta_put(&meta.id, &meta.room_id, &json)
            .await?;
        Ok(())
    }

    async fn owner_add(
        &self,
        room_id: &str,
        user_id: &str,
        media_id: &str,
    ) -> Result<(), MetaError> {
        self.cache
            .local_owner_add(room_id, user_id, media_id)
            .await?;
        Ok(())
    }
}

impl BlockCache for MediaCache {
    async fn block_get(&self, media_id: &str, start: u64) -> Result<Option<Vec<u8>>, BlockError> {
        Ok(self
            .cache
            .get(&keys::local_media_block(media_id, start))
            .await?
            .and_then(|encoded| {
                base64::engine::general_purpose::STANDARD
                    .decode(encoded)
                    .ok()
            }))
    }

    async fn block_put(&self, media_id: &str, start: u64, bytes: &[u8]) -> Result<(), BlockError> {
        let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
        self.cache
            .set_with_ttl(
                &keys::local_media_block(media_id, start),
                &encoded,
                valkey::LOCAL_BLOCK_TTL_SECS,
            )
            .await?;
        self.cache.block_index_add(media_id, start).await?;
        Ok(())
    }
}

impl ViewerStore for MediaCache {
    async fn viewer_get(
        &self,
        room_id: &str,
        user_id: &str,
    ) -> Result<Option<ViewerCapability>, ViewerError> {
        Ok(self
            .cache
            .get(&keys::viewer_capability(room_id, user_id))
            .await?
            .and_then(|json| serde_json::from_str(&json).ok()))
    }

    async fn viewer_put(
        &self,
        room_id: &str,
        user_id: &str,
        cap: &ViewerCapability,
        ttl_secs: u64,
    ) -> Result<(), ViewerError> {
        // The capability and its room index membership land together, so a
        // room sweep never misses a stored key.
        let json =
            serde_json::to_string(cap).map_err(|e| ViewerError::Unavailable(e.to_string()))?;
        self.cache
            .viewer_put_capability(room_id, user_id, &json, ttl_secs)
            .await?;
        Ok(())
    }

    async fn viewer_touch(
        &self,
        room_id: &str,
        user_id: &str,
        ttl_secs: u64,
    ) -> Result<(), ViewerError> {
        self.cache
            .touch(&keys::viewer_capability(room_id, user_id), ttl_secs)
            .await?;
        Ok(())
    }

    async fn viewer_delete(&self, room_id: &str, user_id: &str) -> Result<(), ViewerError> {
        self.cache
            .viewer_delete_capability(room_id, user_id)
            .await?;
        Ok(())
    }

    async fn viewer_delete_room(&self, room_id: &str) -> Result<(), ViewerError> {
        // One round trip: sweep the members index, DEL each capability key
        // it names, then drop the index, without scanning the keyspace.
        self.cache.viewer_sweep_room(room_id).await?;
        Ok(())
    }

    async fn viewer_bind(
        &self,
        room_id: &str,
        user_id: &str,
        token_hash: &str,
        client_ip: &str,
        ttl_secs: u64,
    ) -> Result<bool, ViewerError> {
        // Atomic check-bind-refresh: a concurrent first use loses the bind
        // instead of overwriting it. The script returns `{1, bound}` on
        // success, `{0, bound-or-empty}` on token/IP mismatch, `{-1, ""}`
        // when the capability is missing or corrupt.
        let (code, _bound): (i32, String) = self
            .cache
            .viewer_bind_capability(room_id, user_id, token_hash, client_ip, ttl_secs)
            .await?;
        Ok(code == 1)
    }
}

impl NegCacheBackend for MediaCache {
    type Error = StoreError;

    async fn read_failure(&self, hash: &str) -> Result<Option<String>, Self::Error> {
        self.cache.get(&keys::ytdlp_neg(hash)).await
    }

    async fn write_failure(&self, hash: &str, reason: &str) -> Result<(), Self::Error> {
        self.cache
            .set_with_ttl(&keys::ytdlp_neg(hash), reason, valkey::YTDLP_NEG_TTL_SECS)
            .await
    }
}
