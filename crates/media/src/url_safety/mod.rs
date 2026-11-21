//! SSRF guard: `assertPublicHttpUrl` + DNS re-resolve (PLAN §2.7).
//!
//! Thin re-export of [`bakasync_domain::safety`] (SYNC-204 step 3): the pure
//! parsing, allowlist, and trait-gated DNS checks live in the domain crate
//! with no I/O of their own. Behaviour is unchanged; `realtime` imports from
//! the domain crate directly.

pub mod dns;
pub mod ip;

pub use bakasync_domain::safety::{
    AllowList, AllowListError, DnsLookupError, UrlSafetyError, assert_public_http_url,
    assert_public_http_url_resolved, assert_public_http_url_resolved_with_allowlist,
    assert_public_http_url_with_allowlist,
};
pub use bakasync_domain::safety::{
    DnsLookup, METADATA_IPV4, SystemDns, is_blocked_ip, is_metadata_ip, unwrap_mapped,
};

#[cfg(test)]
mod tests;
