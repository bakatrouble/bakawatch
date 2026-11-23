//! Lock, lease, and media-token repos: ephemeral Valkey state behind the
//! domain traits. Each delegates to the Valkey impl that owns the commands.

use crate::tokens::{ProxyPayload, TokenStoreError};

use crate::valkey::{self, StoreError};

/// Single-flight locks and resolve leases, ephemeral in Valkey.
#[derive(Clone, Debug)]
pub struct LeasesRepo {
    cache: valkey::Store,
}

impl LeasesRepo {
    pub(crate) fn new(cache: valkey::Store) -> Self {
        Self { cache }
    }
}

impl LeasesRepo {
    pub async fn try_acquire(
        &self,
        key: &str,
        token: &str,
        ttl_secs: u64,
    ) -> Result<bool, StoreError> {
        self.cache.try_acquire(key, token, ttl_secs).await
    }

    pub async fn renew(&self, key: &str, token: &str, ttl_secs: u64) -> Result<bool, StoreError> {
        self.cache.renew(key, token, ttl_secs).await
    }

    pub async fn release(&self, key: &str, token: &str) -> Result<(), StoreError> {
        self.cache.release(key, token).await
    }
}

impl LeasesRepo {
    pub async fn write_lease(
        &self,
        key: &str,
        token: &str,
        ttl_secs: u64,
    ) -> Result<(), StoreError> {
        self.cache.write_lease(key, token, ttl_secs).await
    }

    pub async fn lease_owner(&self, key: &str) -> Result<Option<String>, StoreError> {
        self.cache.lease_owner(key).await
    }

    pub async fn renew_lease(
        &self,
        key: &str,
        token: &str,
        ttl_secs: u64,
    ) -> Result<bool, StoreError> {
        self.cache.renew_lease(key, token, ttl_secs).await
    }

    pub async fn release_lease(&self, key: &str, token: &str) -> Result<(), StoreError> {
        self.cache.release_lease(key, token).await
    }

    pub async fn track_pending(&self, member: &str, set_ttl_secs: u64) -> Result<(), StoreError> {
        self.cache.track_pending(member, set_ttl_secs).await
    }

    pub async fn untrack_pending(&self, member: &str) -> Result<(), StoreError> {
        self.cache.untrack_pending(member).await
    }

    pub async fn pending_members(&self) -> Result<Vec<String>, StoreError> {
        self.cache.pending_members().await
    }
}

/// Media proxy tokens and their URL index, ephemeral in Valkey.
#[derive(Clone, Debug)]
pub struct TokensRepo {
    cache: valkey::Store,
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
