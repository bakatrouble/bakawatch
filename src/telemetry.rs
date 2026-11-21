//! Backend telemetry (SYNC-208 step 7: `bakasync-api` crate).
//!
//! The OTLP exporter setup, the `http.server` span middleware, and the
//! [`redact`](bakasync_domain::redact) re-export live in the `bakasync-api`
//! crate. This module re-exports them so the existing
//! `crate::telemetry::*` paths (`main.rs` and the integration tests) keep
//! working unchanged.

pub use bakasync_api::telemetry::*;
