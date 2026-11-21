//! `GET /api/me/rooms` handler tests over the in-process [`KevyStore`].
//!
//! Moved out of the `bakasync-api` crate (SYNC-208 step 7): the fake lives
//! in the monolith test support, so the handler tests run here against the
//! real `KevyStore` instead of a second fake. The fake backend lives in
//! [`backend`], call plumbing in [`helpers`]; scenarios are [`auth`] (who
//! may list) and [`rows`] (row content and ordering).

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

#[path = "my_rooms/auth.rs"]
mod auth;
#[path = "my_rooms/backend.rs"]
mod backend;
#[path = "my_rooms/helpers.rs"]
mod helpers;
#[path = "my_rooms/rows.rs"]
mod rows;
