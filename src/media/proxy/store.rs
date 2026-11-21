//! Proxy token-store backend (T20, PLAN §4).
//!
//! Thin re-export of [`bakasync_domain::tokens`] (SYNC-204 step 3): the
//! [`TokenStore`] trait and the in-memory [`MemoryTokenStore`] fake live in
//! the domain crate. The Valkey [`Store`](crate::storage::valkey::Store)
//! impl stays here — the domain crate must not depend on storage.
//! Behaviour is unchanged; `realtime` imports the trait from the domain
//! crate directly.

use super::token::{ProxyPayload, TokenStoreError};
use crate::storage::valkey::Store;

pub use bakasync_domain::tokens::{MemoryTokenStore, TokenStore};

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
