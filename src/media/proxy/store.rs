//! Proxy token-store backend (T20, PLAN §4).
//!
//! [`TokenStore`] abstracts the `media:proxy:{token}` /
//! `media:proxy:by-url:{hash}` keys (both 7 d sliding TTL). Production
//! implements it for [`Store`](crate::storage::valkey::Store); tests use
//! [`MemoryTokenStore`], whose fake clock proves sliding refresh without
//! sleeping or network.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use super::token::{ProxyPayload, TokenStoreError};
use crate::storage::valkey::Store;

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

impl TokenStore for Store {
    async fn token_get(&self, token: &str) -> Result<Option<ProxyPayload>, TokenStoreError> {
        let raw: Option<String> = self
            .get(&crate::storage::valkey::keys::media_proxy(token))
            .await
            .map_err(TokenStoreError::from)?;
        Ok(raw.and_then(|json| serde_json::from_str(&json).ok()))
    }

    async fn token_put(
        &self,
        token: &str,
        payload: &ProxyPayload,
        ttl_secs: u64,
    ) -> Result<(), TokenStoreError> {
        let json = serde_json::to_string(payload)
            .map_err(|e| TokenStoreError::Unavailable(e.to_string()))?;
        self.set_with_ttl(
            &crate::storage::valkey::keys::media_proxy(token),
            &json,
            ttl_secs,
        )
        .await
        .map_err(TokenStoreError::from)
    }

    async fn token_refresh(&self, token: &str, ttl_secs: u64) -> Result<(), TokenStoreError> {
        self.touch(&crate::storage::valkey::keys::media_proxy(token), ttl_secs)
            .await
            .map_err(TokenStoreError::from)?;
        Ok(())
    }

    async fn by_url_get(&self, url_hash: &str) -> Result<Option<String>, TokenStoreError> {
        self.get(&crate::storage::valkey::keys::media_proxy_by_url(url_hash))
            .await
            .map_err(TokenStoreError::from)
    }

    async fn by_url_put(
        &self,
        url_hash: &str,
        token: &str,
        ttl_secs: u64,
    ) -> Result<(), TokenStoreError> {
        self.set_with_ttl(
            &crate::storage::valkey::keys::media_proxy_by_url(url_hash),
            token,
            ttl_secs,
        )
        .await
        .map_err(TokenStoreError::from)
    }

    async fn by_url_refresh(&self, url_hash: &str, ttl_secs: u64) -> Result<(), TokenStoreError> {
        self.touch(
            &crate::storage::valkey::keys::media_proxy_by_url(url_hash),
            ttl_secs,
        )
        .await
        .map_err(TokenStoreError::from)?;
        Ok(())
    }
}

/// In-memory [`TokenStore`] with a fake clock. Tests set `start_secs`,
/// mint, then [`advance`](Self::advance) past the TTL to prove sliding
/// refresh without sleeping or network.
#[derive(Clone, Debug, Default)]
pub struct MemoryTokenStore {
    inner: Arc<Mutex<MemoryInner>>,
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
            inner: Arc::new(Mutex::new(MemoryInner {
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
