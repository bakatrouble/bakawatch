//! Crate-wide error type.
//!
//! Each module exposes its own typed error; they fold into [`Error`] so
//! handlers and `main` deal with a single type.

use thiserror::Error;

/// Top-level error for the bakawatch backend.
#[derive(Debug, Error)]
pub enum Error {
    /// Configuration failed to load or validate at startup.
    #[error(transparent)]
    Config(#[from] bakawatch_config::ConfigError),
    /// Valkey store failure.
    #[error(transparent)]
    Store(#[from] bakawatch_store::valkey::StoreError),
}
