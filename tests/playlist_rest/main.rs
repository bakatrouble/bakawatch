//! Playlist mutations over REST (moved off the socket).
//!
//! Auth decisions (signed-in allowed, anonymous allowed/denied by room role,
//! outsider denied), error codes, and fan-out on success, driven through the
//! public router with a real session layer over `MemoryStore`. Shared
//! plumbing lives in [`helpers`]; scenarios are [`auth`] (who may mutate),
//! [`add`] (local and URL adds), and [`modify`] (move, remove,
//! retry, and import).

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

#[path = "add.rs"]
mod add;
#[path = "auth.rs"]
mod auth;
#[path = "bad_bodies.rs"]
mod bad_bodies;
#[path = "helpers.rs"]
mod helpers;
#[path = "modify.rs"]
mod modify;
