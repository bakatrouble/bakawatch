//! Proxy token-store backend (T20).
//!
//! The [`TokenStore`](bakasync_domain::tokens::TokenStore) trait lives in
//! the domain crate. The Valkey [`Store`](bakasync_store::valkey::Store)
//! impl lives in the `bakasync-store` crate; tests use that same backend
//! through the kevy test backend.

pub use bakasync_domain::tokens::TokenStore;
