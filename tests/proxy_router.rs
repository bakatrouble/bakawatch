//! `GET`/`HEAD /api/media/proxy/{token}` through the public route:
//! gating, redirects, 409s, and response headers (mirrors the first half of
//! the former `src/media/proxy/tests/handler.rs`, now driven via `oneshot`).
//! Fakes and call plumbing live in [`fakes`]; scenarios are [`gating`]
//! (tokens, rooms, redirects, stale upstreams) and [`responses`] (headers,
//! HEAD, and TTL slides).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::dbg_macro,
    clippy::todo,
    clippy::unimplemented
)]
// Test-only crate: tests fail loudly on bugs instead of threading typed
// errors everywhere (see `Cargo.toml [lints]`).

#[path = "proxy_router/fakes.rs"]
mod fakes;
#[path = "proxy_router/gating.rs"]
mod gating;
#[path = "proxy_router/responses.rs"]
mod responses;

mod support;
