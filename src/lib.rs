//! bakawatch library root.
//!
//! Integration tests use the split-out crates directly (`bakawatch-api`, `bakawatch-store`,
//! `bakawatch-ws`, `bakawatch-media`); the binary (`main.rs`)
//! does the same. What remains here are the binary-owned modules with no
//! crate home yet:
//!
//! * [`cli`]: `admin create` decision logic (`PasswordReader`, `AdminError`,
//!   `ensure_admin`, ...). The storage side is the concrete
//!   `bakawatch_store::repos::AdminRepo`; the decision logic stays binary-owned, and the
//!   `admin_cli` integration tests exercise it through `bakawatch::cli::admin`.
//! * [`web`]: the SPA router the binary merges last (`main.rs`).
//! * [`error`]: the crate-wide error type.
//!
//! Dropping the lib target entirely is not possible: integration tests can
//! only link the library crate, never the binary (`main.rs`), so the
//! `admin_cli` tests need `bakawatch::cli::admin` from here.

pub mod cli;
pub mod error;
pub mod openapi;
pub mod web;

#[cfg(test)]
extern crate self as bakawatch;
