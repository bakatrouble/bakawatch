//! bakasync domain layer: room/playback vocabulary and pure rules, the
//! SSRF guard, and signed proxy-URL helpers. No I/O.
//!
//! Two vocabularies share this crate for now:
//!
//! * room: [`state`], [`state_split`], [`presence`], [`actionlog`],
//!   [`ownership`], [`room_security`], [`room_display_name`], [`caller`],
//!   [`slugs`];
//! * links: [`safety`], [`tokens`], [`thumbnail`].
//!
//! Both sit below `bakasync-store` and `bakasync-wire`, which is why they
//! cannot move into `bakasync-realtime`; the planned split is one crate per
//! vocabulary (Kaneo SYNC #231).
//!
//! Everything here is pure types and functions: no storage, Valkey, reqwest,
//! yt-dlp, ffmpeg, WS transport, telemetry, config, or CLI dependency. I/O
//! lives in the owner crates: the Valkey/SQL store, the media pipeline, the
//! engine, the transports, and the binary.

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

pub mod actionlog;
pub mod caller;
pub mod ownership;
pub mod presence;
pub mod room_display_name;
pub mod room_security;
pub mod safety;
pub mod slugs;
pub mod state;
pub mod state_split;
pub mod thumbnail;
pub mod tokens;
