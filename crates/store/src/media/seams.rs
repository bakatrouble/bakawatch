//! Media storage seams: the traits the media and realtime code program
//! against. [`MediaCache`](crate::store::MediaCache) and
//! [`LiveRooms`](crate::store::LiveRooms) implement them.

use std::fmt::Debug;

use super::model::{
    BlockError, LocalMediaMeta, MetaError, RoomCheckError, ViewerCapability, ViewerError,
};

/// Viewer-capability backend (`viewer:{room}:{user}` keys).
pub trait ViewerStore: Clone + Send + Sync {
    /// Load the capability, or `Ok(None)` when absent, expired, or corrupt.
    fn viewer_get(
        &self,
        room_id: &str,
        user_id: &str,
    ) -> impl Future<Output = Result<Option<ViewerCapability>, ViewerError>> + Send;
    /// Store the capability with a TTL in seconds.
    fn viewer_put(
        &self,
        room_id: &str,
        user_id: &str,
        cap: &ViewerCapability,
        ttl_secs: u64,
    ) -> impl Future<Output = Result<(), ViewerError>> + Send;
    /// Refresh the TTL (sliding expiry on every validated hit).
    fn viewer_touch(
        &self,
        room_id: &str,
        user_id: &str,
        ttl_secs: u64,
    ) -> impl Future<Output = Result<(), ViewerError>> + Send;
    /// Delete one viewer's capability.
    fn viewer_delete(
        &self,
        room_id: &str,
        user_id: &str,
    ) -> impl Future<Output = Result<(), ViewerError>> + Send;
    /// Delete every capability in a room (zero-presence invalidation).
    fn viewer_delete_room(
        &self,
        room_id: &str,
    ) -> impl Future<Output = Result<(), ViewerError>> + Send;
    /// Atomic check-bind-refresh on the capability whose stored hash is
    /// `token_hash`: a concurrent first use loses the bind instead of
    /// overwriting it. `Ok(true)` when the token and IP match (bound or just
    /// bound, TTL refreshed); `Ok(false)` on a token or IP mismatch, or a
    /// missing or corrupt capability.
    fn viewer_bind(
        &self,
        room_id: &str,
        user_id: &str,
        token_hash: &str,
        client_ip: &str,
        ttl_secs: u64,
    ) -> impl Future<Output = Result<bool, ViewerError>> + Send;
}

/// Meta + owner-set backend: `media:local:{id}` and
/// `media:local:room:{room}:owner:{user}`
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

/// Block-cache backend (`media:local:block:*` keys).
pub trait BlockCache: Clone + Send + Sync {
    /// Load one block, or `Ok(None)` when absent or corrupt.
    fn block_get(
        &self,
        media_id: &str,
        start: u64,
    ) -> impl Future<Output = Result<Option<Vec<u8>>, BlockError>> + Send;
    /// Store one block with the 1 h TTL and track its start in
    /// `media:local:blocks:{id}`.
    fn block_put(
        &self,
        media_id: &str,
        start: u64,
        bytes: &[u8],
    ) -> impl Future<Output = Result<(), BlockError>> + Send;
}

/// Storage seam for the negative cache. Implemented by the
/// [`MediaCache`](crate::store::MediaCache) repo over the Valkey cache.
pub trait NegCacheBackend: Sync {
    /// Backend error; any error fails the caller (never silent).
    type Error: Debug + Send;
    /// The cached failure reason, or `None` when absent or expired.
    fn read_failure(
        &self,
        hash: &str,
    ) -> impl Future<Output = Result<Option<String>, Self::Error>> + Send;
    /// Store `reason` for [`YTDLP_NEG_TTL_SECS`](crate::valkey::YTDLP_NEG_TTL_SECS).
    fn write_failure(
        &self,
        hash: &str,
        reason: &str,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
}

/// Room-existence check for proxy tokens. The production impl reads the
/// room state key; room deletion plugs in by replacing the impl.
/// Deleted rooms reject their tokens with 404.
pub trait RoomExists: Clone + Send + Sync {
    /// `true` when the room still exists.
    fn room_exists(
        &self,
        room_id: &str,
    ) -> impl Future<Output = Result<bool, RoomCheckError>> + Send;
}

/// One backend for the whole range route: viewer caps + meta + blocks.
pub trait LocalStore: ViewerStore + MediaMetaStore + BlockCache {}

impl<T: ViewerStore + MediaMetaStore + BlockCache> LocalStore for T {}
