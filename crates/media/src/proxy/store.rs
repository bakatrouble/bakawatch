//! Proxy token-store backend (T20, PLAN §4).
//!
//! Thin re-export of [`bakasync_domain::tokens`] (SYNC-204 step 3): the
//! [`TokenStore`] trait and the in-memory [`MemoryTokenStore`] fake live in
//! the domain crate. The Valkey [`Store`](bakasync_store::valkey::Store)
//! impl lives in the `bakasync-store` crate (SYNC-205 step 4).

pub use bakasync_domain::tokens::{MemoryTokenStore, TokenStore};
