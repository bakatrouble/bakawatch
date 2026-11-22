//! The per-user session index in Valkey (`user:{uid}:sessions`).
//!
//! The index is ephemeral, so the Valkey [`Store`] owns it behind inherent
//! helpers: the password change backfill, the session store, and admin
//! revocation all reach it through here. The `PasswordStore` trait itself
//! lives in [`bakasync_domain::accounts`]; the SQL implementation calls
//! these helpers with its inner cache handle.

use bakasync_domain::sessions::USER_SESSIONS_TTL_SECS;

use crate::valkey::keys::user_sessions;
use crate::valkey::{Store, StoreError};

/// `SADD` the session id, then refresh the index TTL (best-effort liveness
/// signal; the session record is the source of truth).
#[doc(hidden)]
pub const TRACK_SESSION_SCRIPT: &str = r#"redis.call("SADD", KEYS[1], ARGV[1])
redis.call("EXPIRE", KEYS[1], ARGV[2])
return 1"#;

impl Store {
    /// Record `sid` as live for `uid`.
    pub(crate) async fn session_index_add(&self, uid: &str, sid: &str) -> Result<(), StoreError> {
        // The backfill write also refreshes the index TTL, like the
        // session-store scripts, so a live account's index never expires.
        let key = user_sessions(uid);
        let ttl = USER_SESSIONS_TTL_SECS.to_string();
        let _: i64 = self
            .eval(TRACK_SESSION_SCRIPT, &[key.as_str()], &[sid, ttl.as_str()])
            .await?;
        Ok(())
    }

    /// Live session ids tracked for `uid`.
    pub(crate) async fn session_index_ids(&self, uid: &str) -> Result<Vec<String>, StoreError> {
        const SCRIPT: &str = r#"return redis.call("SMEMBERS", KEYS[1])"#;
        let key = user_sessions(uid);
        let empty: &[&str] = &[];
        self.eval(SCRIPT, &[key.as_str()], empty).await
    }

    /// Drop `sid` from `uid`'s index; no-op when absent.
    pub(crate) async fn session_index_remove(
        &self,
        uid: &str,
        sid: &str,
    ) -> Result<(), StoreError> {
        const SCRIPT: &str = r#"redis.call("SREM", KEYS[1], ARGV[1]) return 1"#;
        let key = user_sessions(uid);
        let _: i64 = self.eval(SCRIPT, &[key.as_str()], &[sid]).await?;
        Ok(())
    }
}
