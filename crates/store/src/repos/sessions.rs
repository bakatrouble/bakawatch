//! Session repo: the tower-sessions records and their per-user index, in
//! Valkey. Each method is one atomic script or one command.

use crate::valkey::{self, StoreError};

/// Session records and the `user:{uid}:sessions` index.
#[derive(Clone, Debug)]
pub struct SessionsRepo {
    pub(crate) cache: valkey::Store,
}

impl SessionsRepo {
    pub(crate) fn new(cache: valkey::Store) -> Self {
        Self { cache }
    }

    /// Claim the record key and index it: `true` when the id was free.
    ///
    /// # Errors
    ///
    /// A Valkey failure.
    pub async fn create_record(
        &self,
        key: &str,
        index_key: &str,
        json: &str,
        ttl_secs: u64,
        sid: &str,
        index_ttl_secs: u64,
    ) -> Result<bool, StoreError> {
        self.cache
            .session_create_record(key, index_key, json, ttl_secs, sid, index_ttl_secs)
            .await
    }

    /// Overwrite the record and keep its index membership.
    ///
    /// # Errors
    ///
    /// A Valkey failure.
    pub async fn save_record(
        &self,
        key: &str,
        index_key: &str,
        json: &str,
        ttl_secs: u64,
        sid: &str,
        index_ttl_secs: u64,
    ) -> Result<(), StoreError> {
        self.cache
            .session_save_record(key, index_key, json, ttl_secs, sid, index_ttl_secs)
            .await
    }

    /// The raw record JSON, or `None` when absent.
    ///
    /// # Errors
    ///
    /// A Valkey failure.
    pub async fn get_raw(&self, key: &str) -> Result<Option<String>, StoreError> {
        self.cache.get(key).await
    }

    /// Delete one key; absent keys are ignored.
    ///
    /// # Errors
    ///
    /// A Valkey failure.
    pub async fn delete_key(&self, key: &str) -> Result<(), StoreError> {
        self.cache.del(key).await
    }

    /// Drop the record and its index membership in one step. Returns the
    /// owner uid found, or empty.
    ///
    /// # Errors
    ///
    /// A Valkey failure.
    pub async fn delete_record(&self, key: &str, sid: &str) -> Result<String, StoreError> {
        self.cache.session_delete_record(key, sid).await
    }
}
