//! Media repo: local media meta and owner sets, media blocks, and viewer
//! capabilities. Ephemeral keys in Valkey; each method is one command or one
//! atomic script. The stored record types and the repo's error types live
//! here too.

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::valkey::StoreError;
use crate::valkey::{self, keys};

/// Media repo over the Valkey cache.
#[derive(Clone, Debug)]
pub struct MediaCacheRepo {
    pub(crate) cache: valkey::Store,
}

impl MediaCacheRepo {
    pub(crate) fn new(cache: valkey::Store) -> Self {
        Self { cache }
    }
}

impl MediaCacheRepo {
    pub async fn meta_get(&self, id: &str) -> Result<Option<LocalMediaMeta>, MetaError> {
        Ok(self
            .cache
            .get(&keys::local_media(id))
            .await?
            .and_then(|json| serde_json::from_str(&json).ok()))
    }

    pub async fn meta_put(&self, meta: &LocalMediaMeta) -> Result<(), MetaError> {
        self.cache.local_meta_put(meta).await?;
        Ok(())
    }

    pub async fn owner_add(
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

impl MediaCacheRepo {
    pub async fn block_get(
        &self,
        media_id: &str,
        start: u64,
    ) -> Result<Option<Vec<u8>>, BlockError> {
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

    pub async fn block_put(
        &self,
        media_id: &str,
        start: u64,
        bytes: &[u8],
    ) -> Result<(), BlockError> {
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

impl MediaCacheRepo {
    /// Test observer: the stored viewer capability, read back for assertions.
    #[cfg(any(test, feature = "test-helpers"))]
    pub async fn viewer_get(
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

    pub async fn viewer_put(
        &self,
        room_id: &str,
        user_id: &str,
        cap: &ViewerCapability,
        ttl_secs: u64,
    ) -> Result<(), ViewerError> {
        // The capability and its room index membership land together, so a
        // room sweep never misses a stored key.
        self.cache
            .viewer_put_capability(room_id, user_id, cap, ttl_secs)
            .await?;
        Ok(())
    }

    pub async fn viewer_delete(&self, room_id: &str, user_id: &str) -> Result<(), ViewerError> {
        self.cache
            .viewer_delete_capability(room_id, user_id)
            .await?;
        Ok(())
    }

    pub async fn viewer_delete_room(&self, room_id: &str) -> Result<(), ViewerError> {
        // One round trip: sweep the members index, DEL each capability key
        // it names, then drop the index, without scanning the keyspace.
        self.cache.viewer_sweep_room(room_id).await?;
        Ok(())
    }

    pub async fn viewer_bind(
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

/// Local media meta (`media:local:{id}`, no TTL, removed with its room).
/// Mirrors the `local_file` playlist item fields the range route needs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalMediaMeta {
    /// Media id (the `{id}` in the range route).
    pub id: String,
    /// Owning room.
    pub room_id: String,
    /// Provider identity (the playlist item owner).
    pub owner_user_id: String,
    /// Display name from `local-media:ready`.
    #[serde(default)]
    pub name: String,
    /// Total bytes, declared by the provider. The range route requires it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<u64>,
    /// MIME type from `local-media:ready`, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_type: Option<String>,
    /// Provider marked the item ready via `local-media:ready`.
    #[serde(default)]
    pub ready: bool,
}

/// Stored capability: the token hash plus the viewer identity and bound IP.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewerCapability {
    /// Lowercase hex SHA-256 of the `vt` token (the token itself is never
    /// stored, like the anonymous identity hash).
    pub token_hash: String,
    /// Viewer identity from `uid=`.
    pub user_id: String,
    /// Room from the viewer key.
    pub room_id: String,
    /// IP that first used the token; empty until first use.
    #[serde(default)]
    pub bound_ip: String,
}

/// Backend errors for the media meta store.
#[derive(Debug, thiserror::Error)]
pub enum MetaError {
    /// The store is unreachable or misbehaving.
    #[error("local media store unavailable: {0}")]
    Unavailable(String),
}

impl From<StoreError> for MetaError {
    fn from(err: StoreError) -> Self {
        Self::Unavailable(err.to_string())
    }
}

/// Backend errors for the viewer store.
#[derive(Debug, thiserror::Error)]
pub enum ViewerError {
    /// The store is unreachable or misbehaving.
    #[error("viewer store unavailable: {0}")]
    Unavailable(String),
}

impl From<StoreError> for ViewerError {
    fn from(err: StoreError) -> Self {
        Self::Unavailable(err.to_string())
    }
}

/// Backend errors for the block cache.
#[derive(Debug, thiserror::Error)]
pub enum BlockError {
    /// The store is unreachable or misbehaving.
    #[error("block cache unavailable: {0}")]
    Unavailable(String),
}

impl From<StoreError> for BlockError {
    fn from(err: StoreError) -> Self {
        Self::Unavailable(err.to_string())
    }
}

/// Room-check failures (store unreachable: fail closed with 500).
#[derive(Debug, Error)]
pub enum RoomCheckError {
    /// The store could not answer.
    #[error("room check unavailable: {0}")]
    Store(String),
}

impl From<StoreError> for RoomCheckError {
    fn from(err: StoreError) -> Self {
        Self::Store(err.to_string())
    }
}
