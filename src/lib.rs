//! bakasync library root.
//!
//! Kept for the integration tests in `tests/`: they exercise the real code
//! through these `bakasync::*` paths. The binary (`main.rs`) imports the
//! split-out crates (`bakasync-api`, `bakasync-store`, `bakasync-ws`,
//! `bakasync-media`) directly for config, telemetry, API, auth, storage,
//! realtime, media, and rate limits; the binary-owned `cli`, `error`, and
//! `web` modules live here so both the binary (`bakasync::cli`,
//! `bakasync::web`) and the tests (`bakasync::cli::admin`, ...) keep
//! working paths.

// See `Cargo.toml [lints]`: test code may unwrap/expect freely (unit tests
// run under `cfg(test)`), while production builds deny panicking helpers.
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

pub mod api;
pub mod auth;
pub mod cli;
pub mod config;
pub mod error;
pub mod media;
pub mod ratelimit;
pub mod realtime;
pub mod storage;
pub mod web;

#[cfg(test)]
extern crate self as bakasync;

/// Shared in-process test backend for unit tests (SYNC-188): the
/// `tests/support/kevy_store.rs` file included once, so no `#[path]`
/// duplicates and no `allow(dead_code)` / `allow(clippy::duplicate_mod)` are
/// needed at the call sites. Integration tests use `support::kevy_store`
/// directly; unit tests use `crate::test_support::KevyStore`.
#[cfg(test)]
#[path = "../tests/support/kevy_store.rs"]
mod test_support;
