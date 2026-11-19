//! Media proxy endpoint: token mint + token store (T20, PLAN §2.2 + §4).
//!
//! Tokens are minted by the resolve pipeline (T19) and by the HLS rewrite
//! (T21) for child playlists. Two Valkey keys back each mint, both with the
//! 7 d sliding TTL from [`crate::storage::valkey::conn::MEDIA_PROXY_TTL_SECS`]:
//! `media:proxy:{token}` (the JSON [`ProxyPayload`]) and
//! `media:proxy:by-url:{sha256(url)}` (the token, for URL dedupe). Every
//! successful proxy hit refreshes both expiries, so active streams stay alive.
//!
//! [`MemoryTokenStore`] is the fake-clock in-memory backend used by tests;
//! production implements [`TokenStore`] for [`crate::storage::valkey::Store`].

use base64::Engine as _;
use rand::RngExt as _;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

/// Random bytes per proxy token (PLAN §3: `rand 0.10.4` + `base64 0.23.1`).
pub const PROXY_TOKEN_BYTES: usize = 32;

/// Payload stored at `media:proxy:{token}`. Mirrors the old
/// `ProxyTokenPayload` (`proxy-token.ts`), minus `createdAt` (kept here as
/// `created_at_ms` for audit parity).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProxyPayload {
    /// Upstream URL. For a synthetic playlist token this is an anchor URL
    /// used for the SSRF check only; the body is served instead of fetching.
    pub url: String,
    /// Generated playlist served directly (paired-HLS master from T19).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playlist_body: Option<String>,
    /// Upstream `Referer` (hotlink-protected CDNs).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub referer: Option<String>,
    /// Upstream `User-Agent`; defaults to [`crate::media::proxy::DEFAULT_FETCH_UA`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_agent: Option<String>,
    /// Room that owns this token. `None` means room-independent (old app:
    /// `roomStillExists` passes when `roomId` is undefined).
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

impl From<crate::storage::valkey::StoreError> for TokenStoreError {
    fn from(err: crate::storage::valkey::StoreError) -> Self {
        Self::Unavailable(err.to_string())
    }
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
        write!(hex, "{byte:02x}").expect("writing to a String never fails");
    }
    hex
}

/// Mint failures (see [`crate::media::proxy::mint`]).
///
/// Kept here so token-generator callers name one error type.
#[derive(Debug, Error)]
pub enum MintError {
    /// The URL (or playlist anchor) failed the SSRF gate.
    #[error("refusing to proxy unsafe URL: {0}")]
    SsrfBlocked(#[from] crate::media::url_safety::UrlSafetyError),
    /// The token store failed.
    #[error(transparent)]
    Store(#[from] TokenStoreError),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_tokens_are_url_safe_and_unique() {
        let a = generate_token();
        let b = generate_token();
        assert_ne!(a, b);
        // 32 bytes -> 43 chars unpadded base64url.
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
        // Corrupt payloads parse as absent (old-TS parity: 404, not 500).
        assert!(serde_json::from_str::<ProxyPayload>("{oops").is_err());
    }
}
