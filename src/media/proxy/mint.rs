//! Proxy token minting (T20, PLAN §2.2): SSRF-gated, deduped by URL.
//!
//! Thin re-export of [`bakasync_domain::tokens`] (SYNC-204 step 3): the mint
//! functions live in the domain crate (store access via the [`TokenStore`]
//! trait, DNS via [`DnsLookup`](crate::media::url_safety::dns::DnsLookup),
//! TTL via the domain const). Behaviour is unchanged; `realtime` imports
//! from the domain crate directly.

pub use bakasync_domain::tokens::{
    PAIRED_BLOCKED_COMMENT, PROXY_PATH_PREFIX, mint_or_reuse, mint_synthetic_playlist, proxy_url,
    rewrite_paired_master_body, synthetic_body_has_raw_uri,
};
