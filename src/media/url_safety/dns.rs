//! Injectable DNS lookup for the SSRF resolved check.
//!
//! Thin re-export of [`bakasync_domain::safety`] (SYNC-204 step 3).

pub use bakasync_domain::safety::{DnsLookup, DnsLookupError};
