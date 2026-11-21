//! bakasync library root.
//!
//! SYNC-212: the compatibility shims are gone. Integration tests use the
//! split-out crates directly (`bakasync-api`, `bakasync-store`,
//! `bakasync-ws`, `bakasync-media`, `bakasync-domain`); the binary (`main.rs`)
//! does the same. What remains here are the binary-owned modules with no
//! crate home yet:
//!
//! * [`cli`]: `admin create` decision logic (`PasswordReader`, `AdminError`,
//!   `ensure_admin`, ...). The storage-facing seam (`AdminStore`) lives in
//!   `bakasync-store`; the decision logic stays binary-owned, and the
//!   `admin_cli` integration tests exercise it through `bakasync::cli::admin`.
//! * [`web`]: the SPA router the binary merges last (`main.rs`).
//! * [`error`]: the crate-wide error type.
//!
//! Dropping the lib target entirely is not possible: integration tests can
//! only link the library crate, never the binary (`main.rs`), so the
//! `admin_cli` tests need `bakasync::cli::admin` from here.

// See `Cargo.toml [lints]`: test code may unwrap/expect freely (unit tests
// run under `cfg(test)`), while production builds deny panicking helpers.
#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::dbg_macro,
        clippy::todo,
        clippy::unimplemented
    )
)]

pub mod cli;
pub mod error;
pub mod web;

#[cfg(test)]
extern crate self as bakasync;

/// Shared in-process test backend for unit tests (SYNC-188): the
/// `tests/support/kevy_store.rs` file included once, so no `#[path]`
/// duplicates and no `allow(dead_code)` / `allow(clippy::duplicate_mod)` are
/// needed at the call sites. Integration tests use `support::kevy_store`
/// directly; unit tests use `crate::test_support::KevyStore`.
#[cfg(test)]
#[path = "../tests/support/kevy_store.rs"]
mod test_support;
