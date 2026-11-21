//! Proxy token mint + token store (T20, PLAN §2.2 + §4).
//!
//! Moved from `bakasync::media::proxy::{token, store, mint}` (SYNC-204 step
//! 3): pure payload/meta types, the [`TokenStore`] trait, the in-memory
//! [`MemoryTokenStore`] fake, token helpers, and the SSRF-gated mint
//! functions. All store access goes through [`TokenStore`]; all DNS through
//! [`DnsLookup`](crate::safety::DnsLookup); the TTL is
//! [`MEDIA_PROXY_TTL_SECS`]. The Valkey [`Store`](TODO) impl, the proxy
//! transport/handler, and the HLS rewrite transport stay in the monolith —
//! they need Valkey, reqwest, and the route layer. The monolith re-exports
//! these items from their original `media::proxy::*` paths.

use std::collections::{HashMap, HashSet};

use base64::Engine as _;
use rand::RngExt as _;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::safety::{
    AllowList, DnsLookup, UrlSafetyError, assert_public_http_url_resolved_with_allowlist,
};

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

/// Comment replacing an SSRF-blocked paired child (same rule as T21 in the
/// HLS layer: the private URL is never echoed, never passed through).
pub const PAIRED_BLOCKED_COMMENT: &str = "#EXT-X-PROXY-BLOCKED: child URI dropped (SSRF)";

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
/// `media:proxy:by-url:{hash}` keys (both 7 d sliding TTL). Production
/// implements this for the Valkey store; tests use [`MemoryTokenStore`].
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

/// In-memory [`TokenStore`] with a fake clock. Tests set `start_secs`,
/// mint, then [`advance`](Self::advance) past the TTL to prove sliding
/// refresh without sleeping or network.
#[derive(Clone, Debug, Default)]
pub struct MemoryTokenStore {
    inner: std::sync::Arc<std::sync::Mutex<MemoryInner>>,
}

#[derive(Debug, Default)]
struct MemoryInner {
    now_secs: u64,
    tokens: HashMap<String, (String, u64)>,
    by_url: HashMap<String, (String, u64)>,
}

impl MemoryTokenStore {
    /// Empty store whose clock reads `start_secs`.
    #[must_use]
    pub fn with_clock(start_secs: u64) -> Self {
        Self {
            inner: std::sync::Arc::new(std::sync::Mutex::new(MemoryInner {
                now_secs: start_secs,
                tokens: HashMap::new(),
                by_url: HashMap::new(),
            })),
        }
    }

    /// Move the fake clock forward.
    pub fn advance(&self, secs: u64) {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .now_secs += secs;
    }

    /// Expiry instant of a token key, for sliding-TTL assertions.
    #[must_use]
    pub fn token_expires_at(&self, token: &str) -> Option<u64> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .tokens
            .get(token)
            .map(|(_, exp)| *exp)
    }

    fn live<K, V: Clone>(map: &HashMap<K, (V, u64)>, key: &K, now: u64) -> Option<V>
    where
        K: Eq + std::hash::Hash,
    {
        map.get(key)
            .filter(|(_, exp)| *exp > now)
            .map(|(v, _)| v.clone())
    }
}

impl TokenStore for MemoryTokenStore {
    async fn token_get(&self, token: &str) -> Result<Option<ProxyPayload>, TokenStoreError> {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let payload = Self::live(&inner.tokens, &token.to_owned(), inner.now_secs)
            .and_then(|json| serde_json::from_str(&json).ok());
        Ok(payload)
    }

    async fn token_put(
        &self,
        token: &str,
        payload: &ProxyPayload,
        ttl_secs: u64,
    ) -> Result<(), TokenStoreError> {
        let json = serde_json::to_string(payload)
            .map_err(|e| TokenStoreError::Unavailable(e.to_string()))?;
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let exp = inner.now_secs + ttl_secs;
        inner.tokens.insert(token.to_owned(), (json, exp));
        Ok(())
    }

    async fn token_refresh(&self, token: &str, ttl_secs: u64) -> Result<(), TokenStoreError> {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let now = inner.now_secs;
        if let Some((_, exp)) = inner.tokens.get_mut(token) {
            *exp = now + ttl_secs;
        }
        Ok(())
    }

    async fn by_url_get(&self, url_hash: &str) -> Result<Option<String>, TokenStoreError> {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        Ok(Self::live(
            &inner.by_url,
            &url_hash.to_owned(),
            inner.now_secs,
        ))
    }

    async fn by_url_put(
        &self,
        url_hash: &str,
        token: &str,
        ttl_secs: u64,
    ) -> Result<(), TokenStoreError> {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let exp = inner.now_secs + ttl_secs;
        inner
            .by_url
            .insert(url_hash.to_owned(), (token.to_owned(), exp));
        Ok(())
    }

    async fn by_url_refresh(&self, url_hash: &str, ttl_secs: u64) -> Result<(), TokenStoreError> {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let now = inner.now_secs;
        if let Some((_, exp)) = inner.by_url.get_mut(url_hash) {
            *exp = now + ttl_secs;
        }
        Ok(())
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
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

/// SSRF-gated, deduped mint: SSRF-checks the URL, reuses the live token from
/// the by-url index (upgrading stale referer/room meta), or mints fresh.
pub async fn mint_or_reuse<S, D>(
    store: &S,
    dns: &D,
    allow: &AllowList,
    url: &str,
    meta: MintMeta,
    now_ms: u64,
) -> Result<String, MintError>
where
    S: TokenStore,
    D: DnsLookup,
{
    assert_public_http_url_resolved_with_allowlist(url, dns, allow)?;
    let hash = url_sha256_hex(url);
    if let Some(existing_token) = store.by_url_get(&hash).await?
        && let Some(existing) = store.token_get(&existing_token).await?
    {
        let upgraded = apply_meta(existing.clone(), &meta);
        match upgraded {
            Some(next) => {
                store
                    .token_put(&existing_token, &next, MEDIA_PROXY_TTL_SECS)
                    .await?
            }
            None => {
                store
                    .token_refresh(&existing_token, MEDIA_PROXY_TTL_SECS)
                    .await?;
            }
        }
        store.by_url_refresh(&hash, MEDIA_PROXY_TTL_SECS).await?;
        return Ok(existing_token);
        // Dangling index (token key gone): fall through to a fresh mint.
    }
    let token = generate_token();
    let payload = ProxyPayload {
        url: url.to_owned(),
        playlist_body: meta.playlist_body,
        referer: meta.referer,
        user_agent: meta.user_agent,
        room_id: meta.room_id,
        media_id: meta.media_id,
        created_at_ms: now_ms,
    };
    store
        .token_put(&token, &payload, MEDIA_PROXY_TTL_SECS)
        .await?;
    store
        .by_url_put(&hash, &token, MEDIA_PROXY_TTL_SECS)
        .await?;
    Ok(token)
}

/// Mint a token whose body is served directly (paired-HLS master from T19).
/// `anchor_url` is SSRF-gated and stored for the proxy's check; the body is
/// never fetched. Always a fresh token with no by-url index.
pub async fn mint_synthetic_playlist<S, D>(
    store: &S,
    dns: &D,
    allow: &AllowList,
    playlist_body: String,
    anchor_url: &str,
    meta: MintMeta,
    now_ms: u64,
) -> Result<String, MintError>
where
    S: TokenStore,
    D: DnsLookup,
{
    assert_public_http_url_resolved_with_allowlist(anchor_url, dns, allow)?;
    let token = generate_token();
    let payload = ProxyPayload {
        url: anchor_url.to_owned(),
        playlist_body: Some(playlist_body),
        referer: meta.referer,
        user_agent: meta.user_agent,
        room_id: meta.room_id,
        media_id: meta.media_id,
        created_at_ms: now_ms,
    };
    store
        .token_put(&token, &payload, MEDIA_PROXY_TTL_SECS)
        .await?;
    Ok(token)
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

/// Rewrite a paired-HLS master so every absolute child URI becomes a
/// same-origin `/api/media/proxy/{token}` path, minted through
/// [`mint_or_reuse`] (SSRF-gated, deduped, room context in `meta`). A blocked
/// child is dropped with [`PAIRED_BLOCKED_COMMENT`]; a store failure is
/// returned so the caller fails closed instead of serving raw URLs.
pub async fn rewrite_paired_master_body<S, D>(
    store: &S,
    dns: &D,
    allow: &AllowList,
    body: &str,
    meta: MintMeta,
    now_ms: u64,
) -> Result<String, MintError>
where
    S: TokenStore,
    D: DnsLookup,
{
    let mut candidates: Vec<String> = Vec::new();
    for line in body.lines() {
        let mut rest = line;
        while let Some((pos, quote)) = next_uri_attr(rest) {
            let after = &rest[pos + 5..];
            let Some(end) = after.find(quote) else {
                break;
            };
            let value = after[..end].trim();
            if is_absolute_http(value) && !candidates.iter().any(|seen| seen == value) {
                candidates.push(value.to_owned());
            }
            rest = &after[end + 1..];
        }
        let trimmed = line.trim();
        if !trimmed.is_empty()
            && !trimmed.starts_with('#')
            && is_absolute_http(trimmed)
            && !candidates.iter().any(|seen| seen == trimmed)
        {
            candidates.push(trimmed.to_owned());
        }
    }
    if candidates.is_empty() {
        return Ok(body.to_owned());
    }
    let mut map = HashMap::new();
    let mut blocked = HashSet::new();
    for url in candidates {
        match mint_or_reuse(store, dns, allow, &url, meta.clone(), now_ms).await {
            Ok(token) => {
                map.insert(url, format!("/api/media/proxy/{token}"));
            }
            Err(MintError::SsrfBlocked(_)) => {
                blocked.insert(url);
            }
            Err(store_err @ MintError::Store(_)) => return Err(store_err),
        }
    }
    let mut rewritten = body
        .lines()
        .map(|line| rewrite_paired_line(line, &map, &blocked))
        .collect::<Vec<_>>()
        .join("\n");
    if body.ends_with('\n') {
        rewritten.push('\n');
    }
    Ok(rewritten)
}

fn is_absolute_http(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

/// Earliest `URI="..."` / `URI='...'` attribute in `rest`.
fn next_uri_attr(rest: &str) -> Option<(usize, char)> {
    let double = rest.find("URI=\"").map(|pos| (pos, '"'));
    let single = rest.find("URI='").map(|pos| (pos, '\''));
    match (double, single) {
        (Some((a, qa)), Some((b, qb))) => Some(if a < b { (a, qa) } else { (b, qb) }),
        (Some(found), None) | (None, Some(found)) => Some(found),
        (None, None) => None,
    }
}

/// Rewrite one paired-master line: tag-line `URI` attributes become proxy
/// paths, bare URI lines become proxy paths, blocked children become
/// [`PAIRED_BLOCKED_COMMENT`].
fn rewrite_paired_line(
    line: &str,
    map: &HashMap<String, String>,
    blocked: &HashSet<String>,
) -> String {
    if line.trim_start().starts_with('#') {
        let mut out = String::with_capacity(line.len());
        let mut cursor = line;
        let mut dropped = false;
        while let Some((pos, quote)) = next_uri_attr(cursor) {
            let after = &cursor[pos + 5..];
            let Some(end) = after.find(quote) else {
                break;
            };
            out.push_str(&cursor[..pos + 5]);
            let raw = after[..end].trim();
            if let Some(path) = map.get(raw) {
                out.push_str(path);
            } else if blocked.contains(raw) {
                dropped = true;
                out.push_str(raw);
            } else {
                out.push_str(&after[..end]);
            }
            out.push(quote);
            cursor = &after[end + 1..];
        }
        out.push_str(cursor);
        return if dropped {
            PAIRED_BLOCKED_COMMENT.to_owned()
        } else {
            out
        };
    }
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return line.to_owned();
    }
    if let Some(path) = map.get(trimmed) {
        let indent = line.len() - line.trim_start().len();
        format!("{}{path}", &line[..indent])
    } else if blocked.contains(trimmed) {
        PAIRED_BLOCKED_COMMENT.to_owned()
    } else {
        line.to_owned()
    }
}

fn apply_meta(mut existing: ProxyPayload, meta: &MintMeta) -> Option<ProxyPayload> {
    let changed = existing.referer != meta.referer
        || existing.user_agent != meta.user_agent
        || existing.room_id != meta.room_id
        || existing.media_id != meta.media_id;
    if !changed {
        return None;
    }
    existing.referer.clone_from(&meta.referer);
    existing.user_agent.clone_from(&meta.user_agent);
    existing.room_id.clone_from(&meta.room_id);
    existing.media_id.clone_from(&meta.media_id);
    Some(existing)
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
