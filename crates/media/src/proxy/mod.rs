//! Media proxy (T20, PLAN §2.2 + §4).
//!
//! Token mint + 7 d sliding-TTL store ([`mint`], [`store`], [`token`]),
//! production transport ([`transport`]), allowlisted response headers
//! ([`headers`]), and the `GET`/`HEAD /api/media/proxy/{token}` handler
//! ([`handler`]).
//!
//! Stubs for later tickets (each has a named seam, none fails silently):
//! - HLS rewrite is T21: [`hooks::HlsRewrite`] is implemented by
//!   [`hls::ProxyHls`], which rewrites child URLs to proxy tokens.
//! - Stale-upstream refresh is T21/T25: [`hooks::StaleRefreshHook`]
//!   defaults to [`hooks::NoopStaleRefresh`]; the 409 is still returned.
//! - Room deletion is T25: [`handler::RoomExists`] reads the room state key
//!   today, and deletion plugs in by replacing that impl.

pub mod handler;
pub mod headers;
pub mod hls;
pub mod hls_cache;
pub mod hooks;
pub mod mint;
pub mod routes;
pub mod store;
pub mod token;
pub mod transport;

#[cfg(test)]
mod tests;

pub use handler::{ProxyError, ProxyState, RoomCheckError, RoomExists, serve_proxy};
pub use headers::{DEFAULT_FETCH_UA, hls_target_hint, passthrough_headers, playlist_headers};
pub use hls::{ProxyHls, REWRITTEN_CONTENT_TYPE};
pub use hls_cache::{HLS_REWRITE_CACHE_MAX_ENTRIES, HLS_REWRITE_CACHE_TTL_SECS};
pub use hooks::{HlsRewrite, HlsRewriteOutcome, NoopStaleRefresh, StaleRefreshHook};
pub use mint::{
    PAIRED_BLOCKED_COMMENT, mint_or_reuse, mint_synthetic_playlist, rewrite_paired_master_body,
    synthetic_body_has_raw_uri,
};
pub use routes::{router, router_with};
pub use store::{MemoryTokenStore, TokenStore};
pub use token::{
    MintError, MintMeta, PROXY_TOKEN_BYTES, ProxyPayload, TokenStoreError, generate_token,
    url_sha256_hex,
};
pub use transport::{
    ReqwestUpstream, SystemDns, UpstreamError, UpstreamRequest, UpstreamResponse, UpstreamTransport,
};
