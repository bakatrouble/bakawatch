//! Room engine (SYNC-207 step 6: `bakasync-ws` crate).
//!
//! The room realtime engine — admission, slugs, identity, state, dispatch
//! (router + join flows), presence, playback and playlist mutations,
//! deletion, sweep, and the background jobs — lives in the `bakasync-ws`
//! crate, which depends on `bakasync-domain`, `bakasync-store`, and
//! `bakasync-media` only. This module re-exports it so the existing
//! `crate::realtime::*` paths (REST handlers, `main.rs`, and the
//! integration tests) keep working unchanged.

pub use bakasync_ws::realtime::*;
