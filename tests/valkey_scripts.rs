//! Script tests against the live Valkey: the Lua scripts and the room-state
//! pub/sub, run through the real `Store` on a per-test keyspace.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented
)]
// Test-only crate: tests fail loudly on bugs instead of threading typed
// errors everywhere (see `Cargo.toml [lints]`).

fn stamp() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos()
}

#[path = "valkey_scripts/session_tests.rs"]
mod session_tests;
#[path = "valkey_scripts/state_tests.rs"]
mod state_tests;
