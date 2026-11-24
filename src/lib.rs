//! bakawatch library root.
//!
//! Integration tests use the split-out crates directly (`bakawatch-api`, `bakawatch-store`,
//! `bakawatch-ws`, `bakawatch-media`); the binary (`main.rs`)
//! does the same. What remains here are the binary-owned modules with no
//! crate home yet:
//!
//! * [`cli`]: the `admin create` subcommand handler (`cli::admin::create`).
//!   The decision logic is in `bakawatch_auth::admin::create`.
//! * [`web`]: the SPA router the binary merges last (`main.rs`).
//! * [`error`]: the crate-wide error type.
//!
//! The `admin_cli` integration tests use `bakawatch_auth::admin::create`
//! directly, so the library target is kept for `web`, `openapi` and `error`.

pub mod cli;
pub mod error;
pub mod openapi;
pub mod web;

#[cfg(test)]
extern crate self as bakawatch;
