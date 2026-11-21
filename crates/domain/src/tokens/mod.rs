//! Proxy token mint + token store (T20, PLAN §2.2 + §4).
//!
//! Moved from `bakasync::media::proxy::{token, store, mint}` (SYNC-204 step
//! 3): pure payload/meta types, the [`TokenStore`] trait, token helpers, and
//! the SSRF-gated mint functions ([`mint`]). All store access goes through
//! [`TokenStore`]; all DNS through
//! [`DnsLookup`](crate::safety::DnsLookup); the TTL is
//! [`MEDIA_PROXY_TTL_SECS`]. The Valkey [`Store`](TODO) impl, the proxy
//! transport/handler, and the HLS rewrite transport stay in the monolith —
//! they need Valkey, reqwest, and the route layer. The monolith re-exports
//! these items from their original `media::proxy::*` paths.
//!
//! Domain holds no store implementation: the production backend is the
//! Valkey [`TokenStore`] impl in `bakasync-store`, and tests use that same
//! backend through the kevy test backend — never an in-memory map.

pub mod mint;

pub use mint::{
    PAIRED_BLOCKED_COMMENT, mint_or_reuse, mint_synthetic_playlist, rewrite_paired_master_body,
};

use base64::Engine as _;
use rand::RngExt as _;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::safety::UrlSafetyError;

/// Sliding TTL for `media:proxy:*` keys (PLAN §4: 7 d).
///
/// Single source of truth: `storage::valkey::conn::MEDIA_PROXY_TTL_SECS`
/// re-exports this value.
pub const MEDIA_PROXY_TTL_SECS: u64 = 7 * 24 * 3600;

/// Random bytes per proxy token (PLAN §3: `rand 0.10.4` + `base64 0.23.1`).
pub const PROXY_TOKEN_BYTES: usize = 32;

/// Same-origin proxy path prefix (mirrors the axum route).
pub const PROXY_PATH_PREFIX: &str = "/api/media/proxy/";

/// Same-origin proxy URL for a minted token.
#[must_use]
pub fn proxy_url(token: &str) -> String {
    format!("{PROXY_PATH_PREFIX}{token}")
}

/// Payload stored at `media:proxy:{token}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProxyPayload {
    /// Upstream URL. For a synthetic playlist token this is an anchor URL
    /// used for the SSRF check only; the body is served instead of fetching.
    pub url: String,
    /// Generated playlist served directly (synthetic mints only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playlist_body: Option<String>,
    /// Upstream `Referer` (hotlink-protected CDNs).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub referer: Option<String>,
    /// Upstream `User-Agent`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_agent: Option<String>,
    /// Room that owns this token. `None` means room-independent (no room
    /// check applies).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room_id: Option<String>,
    /// Playlist item this token was minted for, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_id: Option<String>,
    /// Mint time, unix millis.
    pub created_at_ms: u64,
}

/// Mint metadata: everything in [`ProxyPayload`] except `url`/`created_at_ms`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MintMeta {
    /// Generated playlist served directly (synthetic mints only).
    pub playlist_body: Option<String>,
    /// Upstream `Referer`.
    pub referer: Option<String>,
    /// Upstream `User-Agent`.
    pub user_agent: Option<String>,
    /// Owning room.
    pub room_id: Option<String>,
    /// Playlist item id.
    pub media_id: Option<String>,
}

/// Backend errors for [`TokenStore`].
#[derive(Debug, Error)]
pub enum TokenStoreError {
    /// The store is unreachable or misbehaving.
    #[error("proxy token store unavailable: {0}")]
    Unavailable(String),
}

/// Mint failures.
///
/// Kept here so token-generator callers name one error type.
#[derive(Debug, Error)]
pub enum MintError {
    /// The URL (or playlist anchor) failed the SSRF gate.
    #[error("refusing to proxy unsafe URL: {0}")]
    SsrfBlocked(#[from] UrlSafetyError),
    /// The token store failed.
    #[error(transparent)]
    Store(#[from] TokenStoreError),
}

/// Proxy token-store backend: `media:proxy:{token}` /
/// `media:proxy:by-url:{hash}` keys (both 7 d sliding TTL). The Valkey
/// store implements this for production; tests use the same Valkey-backed
/// store through the kevy test backend.
pub trait TokenStore: Clone + Send + Sync {
    /// Load and parse the payload, or `Ok(None)` when absent, expired, or
    /// corrupt (corrupt parses as absent).
    fn token_get(
        &self,
        token: &str,
    ) -> impl Future<Output = Result<Option<ProxyPayload>, TokenStoreError>> + Send;

    /// Store a payload with `ttl_secs` expiry.
    fn token_put(
        &self,
        token: &str,
        payload: &ProxyPayload,
        ttl_secs: u64,
    ) -> impl Future<Output = Result<(), TokenStoreError>> + Send;

    /// Refresh the token key's TTL (sliding expiry on each hit).
    fn token_refresh(
        &self,
        token: &str,
        ttl_secs: u64,
    ) -> impl Future<Output = Result<(), TokenStoreError>> + Send;

    /// Look up the dedupe index, or `Ok(None)` when absent/expired.
    fn by_url_get(
        &self,
        url_hash: &str,
    ) -> impl Future<Output = Result<Option<String>, TokenStoreError>> + Send;

    /// Store the dedupe index with `ttl_secs` expiry.
    fn by_url_put(
        &self,
        url_hash: &str,
        token: &str,
        ttl_secs: u64,
    ) -> impl Future<Output = Result<(), TokenStoreError>> + Send;

    /// Refresh the dedupe index TTL (sliding expiry on each hit).
    fn by_url_refresh(
        &self,
        url_hash: &str,
        ttl_secs: u64,
    ) -> impl Future<Output = Result<(), TokenStoreError>> + Send;
}

/// Generate a fresh proxy token: 32 random bytes, url-safe base64, no pad
/// (43 chars). Uses `rand::rng().fill` on a byte slice plus
/// `URL_SAFE_NO_PAD` — the crates' documented APIs, no handrolled encoding.
#[must_use]
pub fn generate_token() -> String {
    let mut bytes = [0u8; PROXY_TOKEN_BYTES];
    rand::rng().fill(&mut bytes[..]);
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// Lowercase hex SHA-256 of a URL, for the `media:proxy:by-url:{hash}` key.
#[must_use]
pub fn url_sha256_hex(url: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(url.as_bytes());
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

/// Fail-closed guard for served synthetic bodies: `true` when the body still
/// carries an absolute `http(s)` URI — a `URI="..."`/`URI='...'` attribute or
/// a bare URI line. The handler refuses such bodies with 500, so a future
/// regression cannot leak raw upstream URLs to browsers.
#[must_use]
pub fn synthetic_body_has_raw_uri(body: &str) -> bool {
    let lower = body.to_ascii_lowercase();
    for marker in [
        "uri=\"http://",
        "uri=\"https://",
        "uri='http://",
        "uri='https://",
    ] {
        if lower.contains(marker) {
            return true;
        }
    }
    body.lines().any(|line| {
        let trimmed = line.trim_start().to_ascii_lowercase();
        trimmed.starts_with("http://") || trimmed.starts_with("https://")
    })
}

/// Stale-upstream refresh hook: the media proxy fires this on a 401/403 for
/// a payload carrying `room_id` and `media_id`; the real hook re-resolves
/// the item and fans out a refreshed snapshot. The no-op default keeps the
/// 409 standing with no refresh.
pub trait StaleRefreshHook: Clone + Send + Sync {
    /// Handle one stale-upstream payload (fire-and-forget from the proxy).
    fn on_stale_upstream(&self, payload: &ProxyPayload) -> impl Future<Output = ()> + Send;
}

/// [`StaleRefreshHook`] that never refreshes (the 409 stands).
#[derive(Clone, Debug, Default)]
pub struct NoopStaleRefresh;

impl StaleRefreshHook for NoopStaleRefresh {
    async fn on_stale_upstream(&self, _payload: &ProxyPayload) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_tokens_are_url_safe_and_unique() {
        let a = generate_token();
        let b = generate_token();
        assert_ne!(a, b);
        assert_eq!(a.len(), 43);
        assert!(
            a.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        );
    }

    #[test]
    fn url_hash_is_stable_lowercase_hex() {
        let hash = url_sha256_hex("https://cdn.example/v.mp4");
        assert_eq!(hash, url_sha256_hex("https://cdn.example/v.mp4"));
        assert_eq!(hash.len(), 64);
        assert!(hash.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(hash, url_sha256_hex("https://cdn.example/other.mp4"));
    }

    #[test]
    fn payload_round_trips_through_json() {
        let payload = ProxyPayload {
            url: "https://cdn.example/v.mp4".to_owned(),
            playlist_body: None,
            referer: Some("https://app.example/".to_owned()),
            user_agent: None,
            room_id: Some("room-1".to_owned()),
            media_id: None,
            created_at_ms: 7,
        };
        let json = serde_json::to_string(&payload).expect("serializes");
        let back: ProxyPayload = serde_json::from_str(&json).expect("parses");
        assert_eq!(back, payload);
        assert!(serde_json::from_str::<ProxyPayload>("{oops").is_err());
    }
}
