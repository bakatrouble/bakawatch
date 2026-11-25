//! `GET /api/me/rooms` handler tests over the in-process [`SqlStore`],
//! against the live Valkey and SQLite stores. Call plumbing is in [`helpers`];
//! scenarios are [`auth`] (who may list) and [`rows`] (row content and ordering).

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

#[path = "auth.rs"]
mod auth;
#[path = "helpers.rs"]
mod helpers;
#[path = "rows.rs"]
mod rows;
