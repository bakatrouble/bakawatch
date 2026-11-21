//! Rate limiting (SYNC-208 step 7: `bakasync-api` crate).
//!
//! The HTTP governor machinery, the store-backed login throttle, and the
//! rejection counters live in the `bakasync-api` crate (the WS-only bucket
//! types stay in `bakasync-ws`, re-exported through it). This module
//! re-exports them so the existing `crate::ratelimit::*` paths keep working
//! unchanged.

pub use bakasync_api::ratelimit::*;
