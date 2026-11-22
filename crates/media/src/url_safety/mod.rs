//! SSRF guard: `assertPublicHttpUrl` + DNS re-resolve.
//!
//! Thin re-export of [`bakasync_domain::safety`]: the pure
//! parsing, allowlist, and trait-gated DNS checks live in the domain crate
//! with no I/O of their own. `bakasync-ws` imports from the domain crate
//! directly.

pub mod dns;
pub mod ip;

pub use bakasync_domain::safety::{
    AllowList, AllowListError, DnsLookupError, UrlSafetyError, assert_public_http_url,
    assert_public_http_url_resolved, assert_public_http_url_resolved_with_allowlist,
    assert_public_http_url_with_allowlist,
};
pub use bakasync_domain::safety::{
    DnsLookup, METADATA_IPV4, is_blocked_ip, is_metadata_ip, unwrap_mapped,
};
pub use dns::SystemDns;

#[cfg(test)]
mod tests;
