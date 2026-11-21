//! IP classification for the SSRF guard.
//!
//! Thin re-export of [`bakasync_domain::safety`] (SYNC-204 step 3).

pub use bakasync_domain::safety::{METADATA_IPV4, is_blocked_ip, is_metadata_ip, unwrap_mapped};
