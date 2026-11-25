//! `PUT /api/rooms/{id}/participants/{userId}/role` through the public
//! router (mirrors the `PATCH /api/rooms/{id}/settings` coverage in
//! `tests/room_settings.rs`, driven via `oneshot` with a real
//! `SessionManagerLayer` over `MemoryStore`).
//!
//! The harness lives in [`common`]; scenarios are [`owner`] (promote
//! fan-out, own entry, action log), [`permissions`] (non-owner and
//! anonymous callers), and [`validation`] (payload, target, and room).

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

#[path = "room_role/common.rs"]
mod common;
#[path = "room_role/owner.rs"]
mod owner;
#[path = "room_role/permissions.rs"]
mod permissions;
#[path = "room_role/validation.rs"]
mod validation;
