//! Stale-refresh signal and HLS rewrite seam for the media proxy.
//!
//! [`StaleRefreshHook`] fires on upstream 401/403/404/410; the real refresh is
//! HLS rewrite/room deletion, so the default [`NoopStaleRefresh`] only records the signal.
//! [`HlsRewrite`] rewrites HLS playlists; the production impl is
//! [`ProxyHls`](super::hls::ProxyHls).

use bakawatch_store::repos::tokens::ProxyPayload;

pub use bakawatch_store::repos::tokens::{NoopStaleRefresh, StaleRefreshHook};

/// Outcome of the HLS rewrite hook.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HlsRewriteOutcome {
    /// Not a playlist after all, or rewriting disabled: serve unchanged.
    Passthrough,
    /// Rewritten playlist body with its content type.
    Rewritten {
        /// New playlist body.
        body: Vec<u8>,
        /// Content type for the rewritten body.
        content_type: String,
    },
}

/// HLS rewrite seam: rewrites HLS playlists so segment/child URLs point back at
/// proxy tokens (minting child tokens with the parent's referer/room meta).
/// Production impl is [`ProxyHls`](super::hls::ProxyHls); tests inject fakes.
pub trait HlsRewrite: Clone + Send + Sync {
    /// Rewrite (or pass through) an HLS response body.
    fn rewrite_playlist(
        &self,
        body: Vec<u8>,
        content_type: String,
        target_url: String,
        payload: ProxyPayload,
    ) -> impl Future<Output = HlsRewriteOutcome> + Send;
}
