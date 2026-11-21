//! Re-export of the shared redaction helper (SYNC-206 step 5): the pure
//! [`redact`](bakasync_domain::redact) function moved to the domain crate so
//! the media pipeline uses the same copy. Every `crate::telemetry::redact`
//! call site keeps working through this shim.

pub use bakasync_domain::redact::redact;
