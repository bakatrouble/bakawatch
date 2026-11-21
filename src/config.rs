//! Application configuration and CLI (SYNC-208 step 7: `bakasync-api` crate).
//!
//! [`ServeConfig`](bakasync_api::config::ServeConfig) and the clap loader
//! live in the `bakasync-api` crate. This module re-exports them so the
//! existing `crate::config::*` paths (`main.rs` and the integration tests)
//! keep working unchanged.

pub use bakasync_api::config::*;
