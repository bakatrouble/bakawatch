//! Media-token repo: ephemeral Valkey state behind the domain seams.
//! Each delegates to the Valkey impl that owns the commands. The mint types
//! and the token helpers (mint, URL hash, proxy URL) live here with them.

use base64::Engine as _;
use rand::RngExt as _;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::valkey;

/// Media proxy tokens and their URL index, ephemeral in Valkey.
#[derive(Clone, Debug)]
pub struct TokensRepo {
    pub(crate) cache: valkey::Store,
}

impl TokensRepo {
    pub(crate) fn new(cache: valkey::Store) -> Self {
        Self { cache }
    }
}

impl TokensRepo {
    pub async fn token_get(&self, token: &str) -> Result<Option<ProxyPayload>, TokenStoreError> {
        self.cache.token_get(token).await
    }

    pub async fn token_put(
        &self,
        token: &str,
        payload: &ProxyPayload,
        ttl_secs: u64,
    ) -> Result<(), TokenStoreError> {
        self.cache.token_put(token, payload, ttl_secs).await
    }

    pub async fn token_refresh(&self, token: &str, ttl_secs: u64) -> Result<(), TokenStoreError> {
        self.cache.token_refresh(token, ttl_secs).await
    }

    pub async fn by_url_get(&self, url_hash: &str) -> Result<Option<String>, TokenStoreError> {
        self.cache.by_url_get(url_hash).await
    }

    pub async fn by_url_put(
        &self,
        url_hash: &str,
        token: &str,
        ttl_secs: u64,
    ) -> Result<(), TokenStoreError> {
        self.cache.by_url_put(url_hash, token, ttl_secs).await
    }

    pub async fn by_url_refresh(
        &self,
        url_hash: &str,
        ttl_secs: u64,
    ) -> Result<(), TokenStoreError> {
        self.cache.by_url_refresh(url_hash, ttl_secs).await
    }
}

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
