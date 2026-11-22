//! Application configuration and CLI, parsed and loaded by clap.
//!
//! See [`ServeConfig`] for the variable list and `admin create` for the
//! bootstrap subcommand. Precedence is flag > env > default. Conventions:
//! - Default clap behavior for empty env values: an empty value goes to the
//!   value parser. Numbers and booleans then fail to parse (exit code 2).
//!   Optional strings become `Some("")`; an empty `VALKEY_URL` is reported
//!   as missing by [`ServeConfig::validate`], and empty `OIDC_*` values
//!   count as unset in [`ServeConfig::oidc_enabled`]. Everything else keeps
//!   clap's value as-is.
//! - Booleans parse strictly: only `"true"`/`"false"` (case-insensitive).
//!   Anything else is a parse error.
//! - `HTTP_PROXY`/`HTTPS_PROXY`/`NO_PROXY` are read uppercase-only via
//!   clap's `env`. Lowercase spellings are not read here; reqwest's
//!   `Proxy::from_environment` already honors both cases at the HTTP
//!   client layer.
//!
//! Call `dotenvy::dotenv()` before [`Cli::parse`] so a local `.env` file is
//! honored.

// See the crate `Cargo.toml [lints]`: test code may unwrap/expect freely,
// while production builds warn on panicking helpers.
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

pub mod backends;
pub mod cli;
pub mod serve;
#[cfg(test)]
mod tests;
pub mod uptrace;
pub mod validate;

pub use cli::{AdminCommand, Cli, Commands};
pub use serve::ServeConfig;
pub use validate::ConfigError;
