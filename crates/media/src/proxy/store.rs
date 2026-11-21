//! Proxy token-store backend (T20, PLAN §4).
//!
//! Thin re-export of the [`TokenStore`](bakasync_domain::tokens::TokenStore)
//! trait (SYNC-204 step 3): it lives in the domain crate. The Valkey
//! [`Store`](bakasync_store::valkey::Store) impl lives in the
//! `bakasync-store` crate (SYNC-205 step 4); tests use that same backend
//! through the kevy test backend.

pub use bakasync_domain::tokens::TokenStore;
