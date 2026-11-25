//! `PATCH /api/rooms/{id}/settings` through the public router (mirrors the
//! `DELETE /api/rooms/{id}` coverage in `tests/room_delete.rs`, now driven
//! via `oneshot` with a real `SessionManagerLayer` over `MemoryStore`).
//! Shared plumbing lives in [`helpers`]; scenarios are [`owner`]
//! (owner password, empty, and invalid payloads), [`roles`] (guest and
//! moderator limits), and [`anonymous`] (anonymous owner/moderator pairs).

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

#[path = "anonymous.rs"]
mod anonymous;
#[path = "helpers.rs"]
mod helpers;
#[path = "owner.rs"]
mod owner;
#[path = "roles.rs"]
mod roles;
