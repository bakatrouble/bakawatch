//! Live-Valkey end-to-end tests (I02): anonymous rules, slug rules, join,
//! playback sync, and room deletion over HTTP + real WebSocket.
//!
//! Each scenario boots the same route composition `main.rs` mounts for a
//! Valkey-backed server (WS + local auth + room deletion behind the real
//! session layer) on `127.0.0.1:0`. They need `VALKEY_TEST_URL`, which
//! `scripts/test-suite.py` sets (through `mise run test` or `mise run e2e`).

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

mod anon_gate;
mod auth_policy;
mod delete_room;
mod harness;
mod join_playback;
mod room_create;
mod slug_rules;
