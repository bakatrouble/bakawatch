//! Proxy token store over [`KevyStore`](super::super::KevyStore): the same
//! `media:proxy:{token}` / `media:proxy:by-url:{hash}` keys (both 7 d
//! sliding TTL) as the Valkey [`TokenStore`](bakasync_domain::tokens::TokenStore)
//! impl, through the same commands (`SETEX`/`GET`/`EXPIRE`). Corrupt
//! payloads parse as absent, like the Valkey backend. There is no fake
//! clock: TTLs are real, read back with `TTL` for the sliding-TTL
//! assertions.

use super::*;
use bakasync_domain::tokens::{ProxyPayload, TokenStore, TokenStoreError};

fn unavailable(err: String) -> TokenStoreError {
    TokenStoreError::Unavailable(err)
}

#[allow(clippy::unused_async_trait_impl)] // in-memory fake of an async store trait; nothing to await.
impl TokenStore for KevyStore {
    async fn token_get(&self, token: &str) -> Result<Option<ProxyPayload>, TokenStoreError> {
        Ok(self
            .get(&keys::media_proxy(token))
            .and_then(|json| serde_json::from_str(&json).ok()))
    }
    async fn token_put(
        &self,
        token: &str,
        payload: &ProxyPayload,
        ttl_secs: u64,
    ) -> Result<(), TokenStoreError> {
        let json = serde_json::to_string(payload)
            .map_err(|err| TokenStoreError::Unavailable(err.to_string()))?;
        self.cmd(&[
            "SETEX",
            &keys::media_proxy(token),
            &ttl_secs.to_string(),
            &json,
        ])
        .map(|_| ())
        .map_err(unavailable)
    }
    async fn token_refresh(&self, token: &str, ttl_secs: u64) -> Result<(), TokenStoreError> {
        self.cmd(&["EXPIRE", &keys::media_proxy(token), &ttl_secs.to_string()])
            .map(|_| ())
            .map_err(unavailable)
    }
    async fn by_url_get(&self, url_hash: &str) -> Result<Option<String>, TokenStoreError> {
        Ok(self.get(&keys::media_proxy_by_url(url_hash)))
    }
    async fn by_url_put(
        &self,
        url_hash: &str,
        token: &str,
        ttl_secs: u64,
    ) -> Result<(), TokenStoreError> {
        self.cmd(&[
            "SETEX",
            &keys::media_proxy_by_url(url_hash),
            &ttl_secs.to_string(),
            token,
        ])
        .map(|_| ())
        .map_err(unavailable)
    }
    async fn by_url_refresh(&self, url_hash: &str, ttl_secs: u64) -> Result<(), TokenStoreError> {
        self.cmd(&[
            "EXPIRE",
            &keys::media_proxy_by_url(url_hash),
            &ttl_secs.to_string(),
        ])
        .map(|_| ())
        .map_err(unavailable)
    }
}
