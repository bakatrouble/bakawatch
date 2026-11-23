//! Media-token repo: ephemeral Valkey state behind the domain traits.
//! Each delegates to the Valkey impl that owns the commands.

use crate::tokens::{ProxyPayload, TokenStoreError};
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
