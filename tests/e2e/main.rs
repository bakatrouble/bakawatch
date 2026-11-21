//! Live-Valkey end-to-end tests (I02): anonymous rules, slug rules, join,
//! playback sync, and room deletion over HTTP + real WebSocket.
//!
//! Each scenario boots the same route composition `main.rs` mounts for a
//! Valkey-backed server (WS + local auth + room deletion behind the real
//! session layer) on `127.0.0.1:0`. Every test is `#[ignore]`: it needs live
//! Valkey, e.g. `docker run -d --rm -p 127.0.0.1:6399:6379
//! valkey/valkey:9.1-alpine`, then
//! `VALKEY_TEST_URL=redis://127.0.0.1:6399 cargo test --test e2e -- --ignored`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented
)]
// Test-only crate: tests fail loudly on bugs instead of threading typed
// errors everywhere (see `Cargo.toml [lints]`).

mod anon_gate;
mod delete_room;
mod harness;
mod join_playback;
mod slug_rules;
