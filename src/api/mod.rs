//! HTTP API surface (SYNC-208 step 7: `bakasync-api` crate).
//!
//! The REST handlers and the served OpenAPI document live in the
//! `bakasync-api` crate, which depends on `bakasync-domain`,
//! `bakasync-store`, `bakasync-media`, and `bakasync-ws` only. This module
//! re-exports them so the existing `crate::api::rest::*` and
//! `crate::api::openapi::*` paths (`main.rs` and the integration tests)
//! keep working unchanged. The WebSocket transport (`ws`) stays here: it
//! re-exports `bakasync-ws` plus the serve-config seam.

pub use bakasync_api::api::{openapi, rest};
pub mod ws;
