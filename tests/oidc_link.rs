//! OIDC link/unlink (A03): link attaches a verified identity to the
//! logged-in session user (409 on cross-account conflict), unlink drops it
//! unless it is the last login method, and both routes need a session.
//!
//! The fake-IdP harness lives in [`common`]; scenarios are [`link`]
//! (attach and conflict), [`unlink`] (removal rules and provider
//! selection), and [`store`] (store-level bookkeeping).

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

#[path = "oidc_link/common.rs"]
mod common;
#[path = "oidc_link/link.rs"]
mod link;
#[path = "oidc_link/store.rs"]
mod store;
#[path = "oidc_link/unlink.rs"]
mod unlink;
