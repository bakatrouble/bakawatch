//! bakasync library root.
//!
//! Modules are declared here so integration tests can exercise the real
//! router; the binary (`main.rs`) builds on top of this crate.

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

pub mod auth;
pub mod cli;
pub mod config;
pub mod error;
pub mod http_problem;
pub mod media;
pub mod openapi;
pub mod ratelimit;
pub mod realtime;
pub mod rest;
pub mod storage;
pub mod telemetry;
pub mod web;
pub mod ws;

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
