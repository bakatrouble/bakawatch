//! String key commands: plain, TTL'd, and batched reads.
//!
//! Every key goes through [`Store::pk`](super::Store) so the test prefix
//! applies; each command shares the per-operation bound.

use redis::AsyncCommands;

use super::{Store, StoreError};

impl Store {
    /// Read a string value; `None` when the key is absent.
    pub async fn get(&self, key: &str) -> Result<Option<String>, StoreError> {
        let key = self.pk(key);
        self.run("get", Some(key.as_str()), self.conn().get(key.as_str()))
            .await
    }

    /// `true` when a `user:{uid}` account row exists. Room ownership
    /// resolution uses this: an identity with an account row is a `user`,
    /// otherwise `anonymous`.
    pub async fn account_exists(&self, uid: &str) -> Result<bool, StoreError> {
        let key = self.pk(&crate::valkey::keys::user(uid));
        let mut c = self.conn();
        self.run("account_exists", Some(key.as_str()), c.exists(key.clone()))
            .await
    }

    /// Write a string value with no expiry, for keys kept
    /// without a TTL (rooms, accounts, audit log, index sets).
    pub async fn set(&self, key: &str, value: &str) -> Result<(), StoreError> {
        let key = self.pk(key);
        self.run(
            "set",
            Some(key.as_str()),
            self.conn().set(key.as_str(), value),
        )
        .await
    }

    /// Write a string value with a TTL in seconds (`SET EX`), for keys
    /// assigned a TTL (viewer capabilities, previews, proxy entries,
    /// throttles, locks, block cache, rate buckets, heartbeats).
    pub async fn set_with_ttl(
        &self,
        key: &str,
        value: &str,
        ttl_secs: u64,
    ) -> Result<(), StoreError> {
        let key = self.pk(key);
        self.run(
            "set_with_ttl",
            Some(key.as_str()),
            self.conn().set_ex(key.as_str(), value, ttl_secs),
        )
        .await
    }

    /// Atomically set a key only when it is absent, with a TTL in seconds
    /// (`SET key value EX ttl NX`). Returns `true` when this caller won the
    /// key. Used by the yt-dlp extract lock (`media:ytdlp:lock:{hash}`):
    /// exactly one contender wins, the rest wait.
    pub async fn set_nx_with_ttl(
        &self,
        key: &str,
        value: &str,
        ttl_secs: u64,
    ) -> Result<bool, StoreError> {
        let key = self.pk(key);
        let mut cmd = redis::cmd("SET");
        cmd.arg(key.as_str())
            .arg(value)
            .arg("EX")
            .arg(ttl_secs)
            .arg("NX");
        let set: Option<String> = self
            .run(
                "set_nx_with_ttl",
                Some(key.as_str()),
                cmd.query_async(&mut self.conn()),
            )
            .await?;
        Ok(set.is_some())
    }

    /// Refresh a sliding TTL (`EXPIRE`); returns `true` when the key exists.
    /// Used by the 7 d sliding proxy entries and the yt-dlp lock heartbeat.
    #[allow(
        clippy::cast_possible_wrap,
        reason = "callers pass day-scale TTL consts; `as` cannot wrap."
    )]
    pub async fn touch(&self, key: &str, ttl_secs: u64) -> Result<bool, StoreError> {
        let key = self.pk(key);
        self.run(
            "touch",
            Some(key.as_str()),
            self.conn().expire(key.as_str(), ttl_secs as i64),
        )
        .await
    }

    /// Remaining TTL in seconds, or `None` when the key has no TTL or is absent.
    pub async fn ttl(&self, key: &str) -> Result<Option<i64>, StoreError> {
        let key = self.pk(key);
        let secs: i64 = self
            .run("ttl", Some(key.as_str()), self.conn().ttl(key.as_str()))
            .await?;
        if secs < 0 { Ok(None) } else { Ok(Some(secs)) }
    }

    /// Delete a key; no error when it is already absent.
    pub async fn del(&self, key: &str) -> Result<(), StoreError> {
        let key = self.pk(key);
        self.run("del", Some(key.as_str()), self.conn().del(key.as_str()))
            .await
    }

    /// Batched string reads in one round trip: one Lua step that `GET`s
    /// every key. Used for room-state listing (`room:{id}:state` values are
    /// JSON strings), replacing one `GET` per room. Missing keys come back
    /// as `None`, in input order.
    pub async fn mget_many(&self, keys: &[String]) -> Result<Vec<Option<String>>, StoreError> {
        const SCRIPT: &str = r#"local out = {}
        for i, k in ipairs(KEYS) do out[i] = redis.call("GET", k) end
        return out"#;
        if keys.is_empty() {
            return Ok(Vec::new());
        }
        let refs: Vec<&str> = keys.iter().map(String::as_str).collect();
        self.eval(SCRIPT, &refs, &[]).await
    }
}
