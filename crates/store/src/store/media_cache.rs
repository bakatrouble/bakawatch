//! Lock, lease, and media-token repos: ephemeral Valkey state behind the
//! domain traits. Each delegates to the Valkey impl that owns the commands.

use bakasync_domain::leases::{LeaseBackend, LockBackend};
use bakasync_domain::tokens::{ProxyPayload, TokenStore, TokenStoreError};

use crate::valkey::{self, StoreError};

/// Single-flight locks and resolve leases, ephemeral in Valkey.
#[derive(Clone, Debug)]
pub struct Leases {
    cache: valkey::Store,
}

impl Leases {
    pub(crate) fn new(cache: valkey::Store) -> Self {
        Self { cache }
    }
}

impl LockBackend for Leases {
    type Error = StoreError;

    async fn try_acquire(&self, key: &str, token: &str, ttl_secs: u64) -> Result<bool, StoreError> {
        LockBackend::try_acquire(&self.cache, key, token, ttl_secs).await
    }

    async fn renew(&self, key: &str, token: &str, ttl_secs: u64) -> Result<bool, StoreError> {
        LockBackend::renew(&self.cache, key, token, ttl_secs).await
    }

    async fn release(&self, key: &str, token: &str) -> Result<(), StoreError> {
        LockBackend::release(&self.cache, key, token).await
    }
}

impl LeaseBackend for Leases {
    async fn write_lease(&self, key: &str, token: &str, ttl_secs: u64) -> Result<(), StoreError> {
        LeaseBackend::write_lease(&self.cache, key, token, ttl_secs).await
    }

    async fn lease_owner(&self, key: &str) -> Result<Option<String>, StoreError> {
        LeaseBackend::lease_owner(&self.cache, key).await
    }

    async fn renew_lease(&self, key: &str, token: &str, ttl_secs: u64) -> Result<bool, StoreError> {
        LeaseBackend::renew_lease(&self.cache, key, token, ttl_secs).await
    }

    async fn release_lease(&self, key: &str, token: &str) -> Result<(), StoreError> {
        LeaseBackend::release_lease(&self.cache, key, token).await
    }

    async fn track_pending(&self, member: &str, set_ttl_secs: u64) -> Result<(), StoreError> {
        LeaseBackend::track_pending(&self.cache, member, set_ttl_secs).await
    }

    async fn untrack_pending(&self, member: &str) -> Result<(), StoreError> {
        LeaseBackend::untrack_pending(&self.cache, member).await
    }

    async fn pending_members(&self) -> Result<Vec<String>, StoreError> {
        LeaseBackend::pending_members(&self.cache).await
    }
}

/// Media proxy tokens and their URL index, ephemeral in Valkey.
#[derive(Clone, Debug)]
pub struct Tokens {
    cache: valkey::Store,
}

impl Tokens {
    pub(crate) fn new(cache: valkey::Store) -> Self {
        Self { cache }
    }
}

impl TokenStore for Tokens {
    async fn token_get(&self, token: &str) -> Result<Option<ProxyPayload>, TokenStoreError> {
        TokenStore::token_get(&self.cache, token).await
    }

    async fn token_put(
        &self,
        token: &str,
        payload: &ProxyPayload,
        ttl_secs: u64,
    ) -> Result<(), TokenStoreError> {
        TokenStore::token_put(&self.cache, token, payload, ttl_secs).await
    }

    async fn token_refresh(&self, token: &str, ttl_secs: u64) -> Result<(), TokenStoreError> {
        TokenStore::token_refresh(&self.cache, token, ttl_secs).await
    }

    async fn by_url_get(&self, url_hash: &str) -> Result<Option<String>, TokenStoreError> {
        TokenStore::by_url_get(&self.cache, url_hash).await
    }

    async fn by_url_put(
        &self,
        url_hash: &str,
        token: &str,
        ttl_secs: u64,
    ) -> Result<(), TokenStoreError> {
        TokenStore::by_url_put(&self.cache, url_hash, token, ttl_secs).await
    }

    async fn by_url_refresh(&self, url_hash: &str, ttl_secs: u64) -> Result<(), TokenStoreError> {
        TokenStore::by_url_refresh(&self.cache, url_hash, ttl_secs).await
    }
}
