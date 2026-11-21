//! WS-only rate buckets (PLAN §2.7): moved to `bakasync-ws` (SYNC-207 step 6).
//!
//! This module re-exports [`bakasync_ws::ratelimit`] so the original
//! `crate::ratelimit::ws::*` paths (router, schema, health docs, and the
//! rate-limit unit tests) keep working unchanged.

pub use bakasync_ws::ratelimit::{
    PARTICIPANT_UPDATE_CELLS, PARTICIPANT_UPDATE_PERIOD, PLAYBACK_SEEK_CELLS, PLAYBACK_SEEK_PERIOD,
    PLAYLIST_PREVIEW_CELLS, PLAYLIST_PREVIEW_PERIOD, RoomUser, SEEK_PREVIEW_CELLS,
    SEEK_PREVIEW_PERIOD, WEBRTC_SIGNAL_BATCH, WEBRTC_SIGNAL_CELLS, WEBRTC_SIGNAL_PERIOD, WsCheck,
    WsMessageKind, WsRateLimits,
};
