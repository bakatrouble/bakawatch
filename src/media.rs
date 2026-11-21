//! Media re-exports (SYNC-206 step 5: `bakasync-media` crate).
//!
//! The remote/local media pipeline — resolve, proxy, thumbnails, duration,
//! local-file relay, and the yt-dlp wrapper — lives in the `bakasync-media`
//! crate, which depends on `bakasync-domain` and `bakasync-store` only.
//! This module re-exports it so the existing `bakasync::media::*` paths in
//! the integration tests keep working unchanged.
//!
//! The binary no longer uses this shim: `main.rs` builds the yt-dlp handle
//! from the `ytdlp` field of the [`WsConfig`](bakasync_ws::WsConfig) filled
//! by [`ws_config_from_serve`](bakasync_api::ws_config::ws_config_from_serve),
//! which applies the same fill rule the old `ytdlp_config_from_serve` helper
//! used (the media crate never imports the config layer).
//!
//! Kevy-backed unit tests that need a script-capable fake live in
//! `tests/ytdlp_backend.rs` against the monolith `KevyStore`, which
//! implements the media traits; the media crate keeps only its pure tests.

pub use bakasync_media::{duration, local, proxy, resolve, thumbnail, upstream, url_safety, ytdlp};
