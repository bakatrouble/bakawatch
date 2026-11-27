//! Media proxy.
//!
//! Token mint + 7 d sliding-TTL store ([`mint`], backed by
//! [`bakawatch_store::repos::tokens`]), production transport ([`transport`]),
//! allowlisted response headers
//! ([`headers`]), and the `GET`/`HEAD /api/media/proxy/{token}` handler
//! ([`handler`]).
//!
//! Seams (each has a named seam, none fails silently):
//! - HLS rewrite is HLS rewrite: [`hooks::HlsRewrite`] is implemented by
//!   [`hls::ProxyHls`], which rewrites child URLs to proxy tokens.
//! - Stale-upstream refresh is run with HLS rewrite and room deletion: [`hooks::StaleRefreshHook`]
//!   defaults to [`hooks::NoopStaleRefresh`]; the 409 is still returned.
//! - Room deletion: [`handler`] checks the room through
//!   [`bakawatch_store::repos::LiveRoomsRepo::room_exists`]; a deleted room
//!   rejects its tokens with 404.

pub mod handler;
pub mod headers;
pub mod hls;
pub mod hls_cache;
pub mod hooks;
pub mod mint;
pub mod routes;
pub mod transport;

pub use handler::{ProxyError, ProxyState, serve_proxy};
pub use headers::{DEFAULT_FETCH_UA, hls_target_hint, passthrough_headers, playlist_headers};
pub use hls::{ProxyHls, REWRITTEN_CONTENT_TYPE};
pub use hls_cache::{HLS_REWRITE_CACHE_MAX_ENTRIES, HLS_REWRITE_CACHE_TTL_SECS};
pub use hooks::{HlsRewrite, HlsRewriteOutcome, NoopStaleRefresh, StaleRefreshHook};
pub use mint::{
    MintError, PAIRED_BLOCKED_COMMENT, mint_or_reuse, mint_synthetic_playlist,
    rewrite_paired_master_body,
};
pub use routes::{router, router_with};
pub use transport::{
    ReqwestUpstream, UpstreamError, UpstreamRequest, UpstreamResponse, UpstreamTransport,
};
