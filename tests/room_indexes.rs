//! Set-index listings over the in-process [`KevyStore`] plus a SCAN-loop
//! recorder the listing paths must never call (counter stays zero). The
//! fake backend lives in [`backend`]; scenarios are [`indexes`] (account,
//! owner, and room listings) and [`delete`] (delete clears the room and its
//! owner index member).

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

#[path = "room_indexes/backend.rs"]
mod backend;
#[path = "room_indexes/delete.rs"]
mod delete;
#[path = "room_indexes/indexes.rs"]
mod indexes;
