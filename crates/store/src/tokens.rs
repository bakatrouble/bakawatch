//! [`TokenStore`] implementation for [`Store`].
//!
//! Moved from the monolith (SYNC-205 step 4): the Valkey impl used to live
//! at `crate::media::proxy::store`. The trait, payload, and error types
//! live in [`bakasync_domain::tokens`]; the `From<StoreError>` conversion
//! moves here with the impl because the domain crate must not depend on
//! storage.

use bakasync_domain::tokens::{ProxyPayload, TokenStore, TokenStoreError};

use crate::valkey::{Store, keys};

impl TokenStore for Store {
    async fn token_get(&self, token: &str) -> Result<Option<ProxyPayload>, TokenStoreError> {
        let raw: Option<String> = self
            .get(&keys::media_proxy(token))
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
        self.set_with_ttl(&keys::media_proxy(token), &json, ttl_secs)
            .await
            .map_err(TokenStoreError::from)
    }

    async fn token_refresh(&self, token: &str, ttl_secs: u64) -> Result<(), TokenStoreError> {
        self.touch(&keys::media_proxy(token), ttl_secs)
            .await
            .map_err(TokenStoreError::from)?;
        Ok(())
    }

    async fn by_url_get(&self, url_hash: &str) -> Result<Option<String>, TokenStoreError> {
        self.get(&keys::media_proxy_by_url(url_hash))
            .await
            .map_err(TokenStoreError::from)
    }

    async fn by_url_put(
        &self,
        url_hash: &str,
        token: &str,
        ttl_secs: u64,
    ) -> Result<(), TokenStoreError> {
        self.set_with_ttl(&keys::media_proxy_by_url(url_hash), token, ttl_secs)
            .await
            .map_err(TokenStoreError::from)
    }

    async fn by_url_refresh(&self, url_hash: &str, ttl_secs: u64) -> Result<(), TokenStoreError> {
        self.touch(&keys::media_proxy_by_url(url_hash), ttl_secs)
            .await
            .map_err(TokenStoreError::from)?;
        Ok(())
    }
}

impl From<crate::valkey::StoreError> for TokenStoreError {
    fn from(err: crate::valkey::StoreError) -> Self {
        Self::Unavailable(err.to_string())
    }
}
