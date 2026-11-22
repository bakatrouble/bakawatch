//! Proxy token-store backend (T20).
//!
//! The [`TokenStore`](bakasync_domain::tokens::TokenStore) trait lives in
//! the domain crate. The Valkey [`Store`](bakasync_store::valkey::Store)
//! impl lives in the `bakasync-store` crate; tests use that same backend
//! on a live Valkey.

pub use bakasync_domain::tokens::TokenStore;
