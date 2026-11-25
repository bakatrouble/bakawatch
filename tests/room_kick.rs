//! `POST /api/rooms/{id}/participants/{userId}/kick` through the public
//! router (same harness as `tests/room_role.rs`: `oneshot` with a real
//! `SessionManagerLayer` over `MemoryStore`, live Valkey via `live_store`).
//!
//! The harness lives in [`common`]; scenarios are [`permissions`] (who may
//! kick whom), [`anonymous`] (verified identity pairs), and [`notices`]
//! (fan-out order).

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

#[path = "room_kick/anonymous.rs"]
mod anonymous;
#[path = "room_kick/common.rs"]
mod common;
#[path = "room_kick/notices.rs"]
mod notices;
#[path = "room_kick/permissions.rs"]
mod permissions;
