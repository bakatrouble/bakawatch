//! Valkey store layer.
//!
//! [`Store`] wraps a `redis::aio::ConnectionManager` built from the validated
//! `VALKEY_URL`. [`keys`] holds pure key-builder functions for every key
//! family in `PLAN.md` §4.

pub mod conn;
pub mod keys;

pub use conn::{
    APP_ALIVE_TTL_SECS, LOCAL_BLOCK_TTL_SECS, MEDIA_PROXY_TTL_SECS, PLAYLIST_PREVIEW_TTL_SECS,
    RATE_BUCKET_STALE_TTL_SECS, Store, StoreError, VIEWER_CAPABILITY_TTL_SECS,
    YTDLP_LOCK_MAX_TTL_SECS, YTDLP_LOCK_MIN_TTL_SECS, YTDLP_NEG_TTL_SECS,
};
