//! Stale-refresh signal and HLS rewrite seam for the media proxy (T20/T21).
//!
//! [`StaleRefreshHook`] fires on upstream 401/403; the real refresh is
//! T21/T25, so the default [`NoopStaleRefresh`] only records the signal.
//! [`HlsRewrite`] rewrites HLS playlists; the production impl is
//! [`ProxyHls`](super::hls::ProxyHls).

use super::token::ProxyPayload;

/// Hook fired when upstream answers 401/403 (signed URL likely expired).
/// The real refresh — re-resolving the media and re-minting the token — is
/// T21/T25; this default just records the signal without blocking the 409.
pub trait StaleRefreshHook: Clone + Send + Sync {
    /// Handle a stale upstream response for `payload`.
    fn on_stale_upstream(&self, payload: &ProxyPayload) -> impl Future<Output = ()> + Send;
}

/// No-op [`StaleRefreshHook`] (default until T21/T25).
#[derive(Clone, Debug, Default)]
pub struct NoopStaleRefresh;

impl StaleRefreshHook for NoopStaleRefresh {
    async fn on_stale_upstream(&self, _payload: &ProxyPayload) {}
}

/// Outcome of the T21 HLS rewrite hook.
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

/// T21 seam: rewrites HLS playlists so segment/child URLs point back at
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
