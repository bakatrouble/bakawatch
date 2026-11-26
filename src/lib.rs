//! bakawatch library root.
//!
//! Integration tests use the split-out crates directly (`bakawatch-api`, `bakawatch-store`,
//! `bakawatch-ws`, `bakawatch-media`); the binary (`main.rs`)
//! does the same. What remains here are the binary-owned modules with no
//! crate home yet:
//!
//! * [`cli`]: the `Cli`/`Commands` shape and the `admin create` subcommand
//!   handler (`cli::admin::create`). The decision logic is in
//!   `bakawatch_auth::admin::create`.
//! * [`config`]: the serve settings: the clap flags ([`config::ServeFlags`]),
//!   the layered loader (TOML file < `.env` file < environment < flags) and
//!   the merged [`config::ServeArgs`] with its cross-field rules and startup
//!   summary.
//! * [`app`]: the assembled served router (`build_app`), shared by the binary
//!   and the root integration tests.
//! * [`web`]: the SPA router merged by [`app::build_app`].
//! * [`error`]: the crate-wide error type.
//!
//! The `admin_cli` integration tests use `bakawatch_auth::admin::create`
//! directly, so the library target is kept for `web`, `openapi` and `error`.

pub mod app;
pub mod cli;
pub mod config;
pub mod error;
pub mod openapi;
pub mod shutdown;
pub mod web;
