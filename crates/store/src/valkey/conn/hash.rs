//! HASH key commands, single-field and batched.

use redis::AsyncCommands;

use super::{Store, StoreError};

impl Store {
    /// Write one field of a HASH key (no TTL). Used for identity hashes
    /// (`room:{id}:identity`).
    pub async fn hset(&self, key: &str, field: &str, value: &str) -> Result<(), StoreError> {
        let key = self.pk(key);
        self.run(
            "hset",
            Some(key.as_str()),
            self.conn().hset(key.as_str(), field, value),
        )
        .await
    }

    /// Read one field of a HASH key; `None` when the key or field is absent.
    pub async fn hget(&self, key: &str, field: &str) -> Result<Option<String>, StoreError> {
        let key = self.pk(key);
        self.run(
            "hget",
            Some(key.as_str()),
            self.conn().hget(key.as_str(), field),
        )
        .await
    }

    /// Read all members of a SET key; empty when the key is absent. Used for
    /// `user:{uid}:identities`.
    pub async fn smembers(&self, key: &str) -> Result<Vec<String>, StoreError> {
        let key = self.pk(key);
        self.run(
            "smembers",
            Some(key.as_str()),
            self.conn().smembers(key.as_str()),
        )
        .await
    }
}
