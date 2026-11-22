//! Proxy token minting (T20): SSRF-gated, deduped by URL.
//!
//! The mint functions live in [`bakasync_domain::tokens`] (store access via
//! the [`TokenStore`] trait, DNS via
//! [`DnsLookup`](crate::url_safety::dns::DnsLookup), TTL via the domain
//! const). `bakasync-ws` imports from the domain crate directly.

pub use bakasync_domain::tokens::{
    PAIRED_BLOCKED_COMMENT, PROXY_PATH_PREFIX, mint_or_reuse, mint_synthetic_playlist, proxy_url,
    rewrite_paired_master_body, synthetic_body_has_raw_uri,
};
