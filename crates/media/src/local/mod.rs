//! Local-file relay (L01, PLAN §2.6): HTTP range route + provider channel.
//!
//! The provider browser holds the `File`; the server never sees uploads
//! (`POST /api/media/local` stays 410). Viewers fetch byte ranges through
//! `GET/HEAD /api/media/local/{id}?vt=&uid=` (the monolith range route),
//! which validates a viewer capability ([`viewer`]), parses the `Range`
//! header ([`range`]), serves 256 KiB blocks from the block cache
//! ([`blocks`]), and reads missing blocks from the provider over the WS
//! fan-out ([`relay`]).
//!
//! Wire shapes (§2.3): S2C `local-media:read
//! {requestId,localMediaId,start,end}`, C2S `local-media:chunk
//! {requestId,localMediaId,data?,error?}` (JSON with base64 `data`, or the
//! binary-frame fast path `u32 BE id-len || requestId || raw bytes` via
//! [`relay::encode_chunk_frame`] / [`relay::parse_chunk_frame`]), C2S
//! `local-media:ready {localMediaId,name?,size?,contentType?,ready?}`.
//!
//! `playlist:add:local` inserts the item op in the monolith realtime layer,
//! so relay meta is published by `local-media:ready` and the matching item
//! flips to `ready` there.

pub mod blocks;
pub mod hls;
pub mod range;
pub mod relay;
pub mod viewer;
#[cfg(any(test, feature = "test-helpers"))]
mod viewer_memory;
mod viewer_valkey;

pub use blocks::{BLOCK_BYTES, BlockCache, BlockError, blocks_for_range};
// SYNC-223: in-memory block cache for tests, behind `test-helpers` so
// release builds never contain it.
#[cfg(any(test, feature = "test-helpers"))]
pub use blocks::MemoryBlockCache;
pub use hls::{
    ABR_PUBLISH_MESSAGE_TYPE, ABR_READY_MESSAGE_TYPE, AbrInfo, AbrPublish, AbrPublishError,
    AbrPublishFields, AbrVariant, HLS_CONTENT_TYPE, HLS_MAX_AGE_SECS, MAX_VARIANTS, MIN_VARIANTS,
    SEGMENT_SECS, abr_ready_event, apply_abr_to_meta, master_playlist_text, parse_abr_publish,
    plan_segments, variant_playlist_text,
};
pub use range::{
    MAX_AGE_SECS, MAX_SINGLE_READ_BYTES, ParsedRange, RangeError, content_range_value,
    parse_range_header,
};
pub use relay::{
    ChunkError, ChunkMessage, ChunkOutcome, ChunkParseError, IncomingChunk, PendingChunks,
    ProviderTable, SocketId, encode_chunk_frame, local_media_read_event,
    local_media_read_event_for, parse_chunk_frame, parse_chunk_payload,
};
pub use viewer::{
    ValidateOutcome, ViewerCapability, ViewerError, ViewerStore, hash_viewer_token,
    invalidate_room_viewers, invalidate_viewer, issue_viewer_capability, mint_viewer_token,
    validate_viewer_capability,
};

use serde::{Deserialize, Serialize};

use bakasync_store::valkey::keys;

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
    /// ABR record from `local-media:abr:publish`, if the provider published
    /// renditions (L03; absent until the first publish).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub abr: Option<AbrInfo>,
}

/// Backend errors for [`MediaMetaStore`].
#[derive(Debug, thiserror::Error)]
pub enum MetaError {
    /// The store is unreachable or misbehaving.
    #[error("local media store unavailable: {0}")]
    Unavailable(String),
}

impl From<bakasync_store::valkey::StoreError> for MetaError {
    fn from(err: bakasync_store::valkey::StoreError) -> Self {
        Self::Unavailable(err.to_string())
    }
}

/// Meta + owner-set backend: `media:local:{id}` and
/// `media:local:room:{room}:owner:{user}` (PLAN §4).
pub trait MediaMetaStore: Clone + Send + Sync {
    /// Load the meta, or `Ok(None)` when absent or corrupt.
    fn meta_get(
        &self,
        id: &str,
    ) -> impl Future<Output = Result<Option<LocalMediaMeta>, MetaError>> + Send;
    /// Persist the whole meta JSON (no TTL; removed with its room).
    fn meta_put(&self, meta: &LocalMediaMeta)
    -> impl Future<Output = Result<(), MetaError>> + Send;
    /// Add `media_id` to the owner's set for the room.
    fn owner_add(
        &self,
        room_id: &str,
        user_id: &str,
        media_id: &str,
    ) -> impl Future<Output = Result<(), MetaError>> + Send;
}

impl MediaMetaStore for bakasync_store::valkey::Store {
    async fn meta_get(&self, id: &str) -> Result<Option<LocalMediaMeta>, MetaError> {
        Ok(self
            .get(&keys::local_media(id))
            .await?
            .and_then(|json| serde_json::from_str(&json).ok()))
    }

    async fn meta_put(&self, meta: &LocalMediaMeta) -> Result<(), MetaError> {
        let json =
            serde_json::to_string(meta).map_err(|e| MetaError::Unavailable(e.to_string()))?;
        self.local_meta_put(&meta.id, &meta.room_id, &json).await?;
        Ok(())
    }

    async fn owner_add(
        &self,
        room_id: &str,
        user_id: &str,
        media_id: &str,
    ) -> Result<(), MetaError> {
        self.local_owner_add(room_id, user_id, media_id).await?;
        Ok(())
    }
}

/// One backend for the whole range route: viewer caps + meta + blocks.
pub trait LocalStore: ViewerStore + MediaMetaStore + BlockCache {}

impl<T: ViewerStore + MediaMetaStore + BlockCache> LocalStore for T {}

/// In-memory [`LocalStore`] for tests (no network, fake clock for viewer
/// TTLs). Blocks and metas never expire here; viewer entries do.
/// Behind the `test-helpers` feature (SYNC-223) so release builds never
/// contain it: integration tests enable the feature via dev-dependencies.
#[cfg(any(test, feature = "test-helpers"))]
#[derive(Clone, Debug, Default)]
pub struct MemoryLocalStore {
    inner: std::sync::Arc<std::sync::Mutex<MemoryInner>>,
}

#[cfg(any(test, feature = "test-helpers"))]
#[derive(Debug, Default)]
struct MemoryInner {
    now_secs: u64,
    viewers: std::collections::HashMap<(String, String), (String, u64)>,
    /// `room -> users` mirror of the `viewer:{room}:members` index, so the
    /// fake sweeps the index like the Valkey script.
    viewer_members: std::collections::HashMap<String, std::collections::HashSet<String>>,
    touches: std::collections::HashMap<(String, String), u64>,
    metas: std::collections::HashMap<String, String>,
    owner_sets: std::collections::HashMap<(String, String), Vec<String>>,
    room_ids: std::collections::HashMap<String, std::collections::HashSet<String>>,
    blocks: std::collections::HashMap<(String, u64), Vec<u8>>,
    block_index: std::collections::HashSet<(String, u64)>,
}

#[cfg(any(test, feature = "test-helpers"))]
impl MemoryLocalStore {
    /// Empty store whose clock reads `start_secs`.
    #[must_use]
    pub fn with_clock(start_secs: u64) -> Self {
        Self {
            inner: std::sync::Arc::new(std::sync::Mutex::new(MemoryInner {
                now_secs: start_secs,
                ..MemoryInner::default()
            })),
        }
    }

    /// Move the fake clock forward.
    pub fn advance(&self, secs: u64) {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .now_secs += secs;
    }

    /// Expiry of a viewer capability, for sliding-TTL assertions.
    #[must_use]
    pub fn viewer_expires_at(&self, room_id: &str, user_id: &str) -> Option<u64> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .viewers
            .get(&(room_id.to_owned(), user_id.to_owned()))
            .map(|(_, exp)| *exp)
    }

    /// How often `viewer_touch` ran for a viewer (refresh-on-activity proof).
    #[must_use]
    pub fn viewer_touches(&self, room_id: &str, user_id: &str) -> u64 {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .touches
            .get(&(room_id.to_owned(), user_id.to_owned()))
            .copied()
            .unwrap_or(0)
    }
}

#[cfg(any(test, feature = "test-helpers"))]
#[allow(clippy::unused_async_trait_impl)] // in-memory fake of an async store trait; nothing to await.
impl MediaMetaStore for MemoryLocalStore {
    async fn meta_get(&self, id: &str) -> Result<Option<LocalMediaMeta>, MetaError> {
        Ok(self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .metas
            .get(id)
            .and_then(|json| serde_json::from_str::<LocalMediaMeta>(json).ok()))
    }

    async fn meta_put(&self, meta: &LocalMediaMeta) -> Result<(), MetaError> {
        let json =
            serde_json::to_string(meta).map_err(|e| MetaError::Unavailable(e.to_string()))?;
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        inner.metas.insert(meta.id.clone(), json);
        inner
            .room_ids
            .entry(meta.room_id.clone())
            .or_default()
            .insert(meta.id.clone());
        Ok(())
    }

    async fn owner_add(
        &self,
        room_id: &str,
        user_id: &str,
        media_id: &str,
    ) -> Result<(), MetaError> {
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        inner
            .owner_sets
            .entry((room_id.to_owned(), user_id.to_owned()))
            .or_default()
            .push(media_id.to_owned());
        inner
            .room_ids
            .entry(room_id.to_owned())
            .or_default()
            .insert(media_id.to_owned());
        Ok(())
    }
}

#[cfg(any(test, feature = "test-helpers"))]
#[allow(clippy::unused_async_trait_impl)] // in-memory fake of an async cache trait; nothing to await.
impl BlockCache for MemoryLocalStore {
    async fn block_get(&self, media_id: &str, start: u64) -> Result<Option<Vec<u8>>, BlockError> {
        Ok(self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .blocks
            .get(&(media_id.to_owned(), start))
            .cloned())
    }

    async fn block_put(&self, media_id: &str, start: u64, bytes: &[u8]) -> Result<(), BlockError> {
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        inner
            .blocks
            .insert((media_id.to_owned(), start), bytes.to_vec());
        inner.block_index.insert((media_id.to_owned(), start));
        Ok(())
    }
}
