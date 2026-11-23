//! Proxy token storage: the payload and meta types, token and URL-hash
//! helpers, and the TTL constants. The Valkey methods live in
//! [`crate::store::tokens`]. The SSRF-gated mint functions and
//! [`MintError`] live in `bakawatch-media`, which owns the SSRF gate; this
//! module has no network or DNS dependency.

use base64::Engine as _;
use rand::RngExt as _;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

/// Sliding TTL for `media:proxy:*` keys (7 d).
///
/// Single source of truth: `bakawatch_store::valkey::conn` re-exports this value.
pub const MEDIA_PROXY_TTL_SECS: u64 = 7 * 24 * 3600;

/// Random bytes per proxy token (`rand` + `base64`).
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

/// Backend errors for the proxy token store.
#[derive(Debug, Error)]
pub enum TokenStoreError {
    /// The store is unreachable or misbehaving.
    #[error("proxy token store unavailable: {0}")]
    Unavailable(String),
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
