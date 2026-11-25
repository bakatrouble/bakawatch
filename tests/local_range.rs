//! Local-file relay integration tests (L01): range route end to end with the
//! live store and a fake provider channel (no network).
//!
//! The fake provider subscribes to the in-process fan-out, answers
//! `local-media:read` events by completing the parked request, and counts
//! reads — so a second identical GET must not cause a second provider read.
//!
//! The harness lives in [`common`]; scenarios are [`gating`] (viewer
//! capability), [`ranges`] (range and HEAD semantics), [`provider`] (cache
//! and timeout), and [`extractor`] (governor key extraction).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented,
    reason = "test code: panics and dbg output are the failure report"
)]
// Test-only crate: tests fail loudly on bugs instead of threading typed
// errors everywhere (see `Cargo.toml [lints]`).

#[path = "local_range/common.rs"]
mod common;
#[path = "local_range/extractor.rs"]
mod extractor;
#[path = "local_range/gating.rs"]
mod gating;
#[path = "local_range/provider.rs"]
mod provider;
#[path = "local_range/ranges.rs"]
mod ranges;
