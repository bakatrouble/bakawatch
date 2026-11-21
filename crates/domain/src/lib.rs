//! bakasync domain layer: pure room state, playlist/playback models,
//! media model types, SSRF-guard types, token/lease helpers, and WS
//! wire-schema types with no I/O.
//!
//! Everything here is pure types and functions: no storage, Valkey, reqwest,
//! yt-dlp, ffmpeg, WS transport, telemetry, config, or CLI dependency. The
//! monolith (`bakasync`) re-exports these items from their original
//! `bakasync::{realtime, media, api::ws::schema}::*` paths, so callers and
//! tests keep working while `realtime` stops importing from `media`/`api`.
//!
//! I/O stays in the monolith: the Valkey `Store` impls, the yt-dlp
//! extractor/runner, the CORS prober transport, the ffprobe/ffmpeg
//! generators, the proxy/route handlers, and the WS transport/router. See
//! the step-3 report for the per-module reason.

// See the crate `Cargo.toml [lints]`: test code may unwrap/expect freely,
// while production builds warn on panicking helpers.
#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::dbg_macro,
        clippy::todo,
        clippy::unimplemented
    )
)]

pub mod accounts;
pub mod actionlog;
pub mod envelope;
pub mod fanout;
pub mod identities;
pub mod import_views;
pub mod join_msg;
pub mod leases;
pub mod media;
pub mod notices;
pub mod ownership;
pub mod playback_msg;
pub mod playlist_msg;
pub mod presence;
pub mod presence_msg;
pub mod redact;
pub mod room_display_name;
pub mod room_security;
pub mod safety;
pub mod sessions;
pub mod slugs;
pub mod snapshot;
pub mod state;
pub mod thumbnail;
pub mod tokens;
