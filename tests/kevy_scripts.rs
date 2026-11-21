//! Script tests against kevy (SYNC-98), the test-only in-process
//! Redis-compatible server.
//!
//! Each test spawns kevy on a free port (`KEVY_BIN`, default `kevy` on
//! `PATH`) and kills it by PID on drop. Ignored by default: run with
//! `KEVY_BIN=/home/user/.cargo/bin/kevy cargo test --test kevy_scripts -- --include-ignored`.
//! When the binary is absent the tests print a SKIP line and pass, so
//! plain `cargo test` stays green without kevy.
//!
//! NOT covered here (kevy gap, reported in SYNC-98): the `delete_room`
//! live tests stay Valkey-only until kevy is validated for the
//! `remove_from_index` SREM script.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented
)]
// Test-only crate: tests fail loudly on bugs instead of threading typed
// errors everywhere (see `Cargo.toml [lints]`).

mod support;

use bakasync_store::valkey::Store;

fn stamp() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos()
}

async fn kevy_store() -> Option<(support::KevyServer, Store)> {
    let server = support::KevyServer::try_start()?;
    let store = bakasync_store::test_helpers::connect_store(&server.url())
        .await
        .expect("connect to kevy");
    assert!(store.is_healthy().await, "kevy PING must succeed");
    Some((server, store))
}

#[path = "kevy_scripts/session_tests.rs"]
mod session_tests;
#[path = "kevy_scripts/state_tests.rs"]
mod state_tests;
