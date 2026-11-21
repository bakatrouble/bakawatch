//! Authentication: local accounts, OIDC, sessions (SYNC-208 step 7: `bakasync-api` crate).
//!
//! The HTTP/session auth used by the API layer and `main` lives in the
//! `bakasync-api` crate. This module re-exports it so the existing
//! `crate::auth::*` paths (`main.rs` and the integration tests) keep
//! working unchanged.

pub use bakasync_api::auth::*;
