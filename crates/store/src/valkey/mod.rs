//! Valkey store layer.
//!
//! [`Store`] wraps a `redis::aio::ConnectionManager` built from the validated
//! `VALKEY_URL`. [`keys`] holds pure key-builder functions for every key
//! family.

pub mod conn;
pub(crate) mod json_codec;
pub mod keys;
pub mod scripts;
pub mod timeout;

pub use conn::{
    DEFAULT_OP_TIMEOUT_MS, LOCAL_BLOCK_TTL_SECS, PLAYLIST_PREVIEW_TTL_SECS, Store, StoreError,
    VIEWER_CAPABILITY_TTL_SECS, YTDLP_LOCK_MAX_TTL_SECS, YTDLP_LOCK_MIN_TTL_SECS,
};

/// Sliding TTL for `media:proxy:*` keys (7 d).
pub const MEDIA_PROXY_TTL_SECS: u64 = 7 * 24 * 3600;
/// TTL for the `user:{uid}:sessions` index: the session lifetime plus one
/// day of headroom, refreshed on every session write so a live account's
/// index never expires out from under it.
pub const USER_SESSIONS_TTL_SECS: u64 = 31 * 24 * 3600;

pub use timeout::with_timeout;
