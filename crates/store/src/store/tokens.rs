//! Proxy token methods on [`Store`].
//!
//! The payload and error types live in [`crate::repos::tokens`]; the
//! `From<StoreError>` conversion lives here with the impl.

use crate::repos::tokens::{ProxyPayload, TokenStoreError};
use crate::valkey::{Store, keys};

impl Store {
    pub(crate) async fn token_get(
        &self,
        token: &str,
    ) -> Result<Option<ProxyPayload>, TokenStoreError> {
        let raw: Option<String> = self
            .get(&keys::media_proxy(token))
            .await
            .map_err(TokenStoreError::from)?;
        Ok(raw.and_then(|json| serde_json::from_str(&json).ok()))
    }

    pub(crate) async fn token_put(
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

    pub(crate) async fn token_refresh(
        &self,
        token: &str,
        ttl_secs: u64,
    ) -> Result<(), TokenStoreError> {
        self.touch(&keys::media_proxy(token), ttl_secs)
            .await
            .map_err(TokenStoreError::from)?;
        Ok(())
    }

    pub(crate) async fn by_url_get(
        &self,
        url_hash: &str,
    ) -> Result<Option<String>, TokenStoreError> {
        self.get(&keys::media_proxy_by_url(url_hash))
            .await
            .map_err(TokenStoreError::from)
    }

    pub(crate) async fn by_url_put(
        &self,
        url_hash: &str,
        token: &str,
        ttl_secs: u64,
    ) -> Result<(), TokenStoreError> {
        self.set_with_ttl(&keys::media_proxy_by_url(url_hash), token, ttl_secs)
            .await
            .map_err(TokenStoreError::from)
    }

    pub(crate) async fn by_url_refresh(
        &self,
        url_hash: &str,
        ttl_secs: u64,
    ) -> Result<(), TokenStoreError> {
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
