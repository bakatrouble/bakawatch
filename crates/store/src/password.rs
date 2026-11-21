//! [`PasswordStore`] implementations for [`Store`].
//!
//! Moved from the monolith (SYNC-205 step 4): the Valkey impl used to live
//! at `crate::api::rest::account_routes` next to the password endpoints.
//! The trait itself lives in [`bakasync_domain::accounts`]; the inherent
//! session-index script moves with the impl because no other module needs
//! it. The monolith re-exports the script from its original path for the
//! in-process test backend. (The SQL impl lives in [`crate::sql`], next to
//! the other `SqlStore` repository impls.)

use crate::valkey::keys::user_sessions;
use bakasync_domain::accounts::PasswordStore;
use bakasync_domain::sessions::USER_SESSIONS_TTL_SECS;

use crate::valkey::{Store, keys};

/// Account writes plus the per-user session index the password change
/// needs. `SADD` the session id, then refresh the
/// index TTL (best-effort liveness signal; the session record is the
/// source of truth).
#[doc(hidden)]
pub const TRACK_SESSION_SCRIPT: &str = r#"redis.call("SADD", KEYS[1], ARGV[1])
redis.call("EXPIRE", KEYS[1], ARGV[2])
return 1"#;

impl PasswordStore for Store {
    async fn set_password_hash(&self, uid: &str, hash: &str) -> Result<(), Self::Error> {
        self.hset(&keys::user(uid), "password_hash", hash).await
    }

    async fn track_session(&self, uid: &str, sid: &str) -> Result<(), Self::Error> {
        // The backfill write also refreshes the index TTL, like the
        // session-store scripts, so a live account's index never expires.
        let key = user_sessions(uid);
        let ttl = USER_SESSIONS_TTL_SECS.to_string();
        let _: i64 = self
            .eval(TRACK_SESSION_SCRIPT, &[key.as_str()], &[sid, ttl.as_str()])
            .await?;
        Ok(())
    }

    async fn live_session_ids(&self, uid: &str) -> Result<Vec<String>, Self::Error> {
        const SCRIPT: &str = r#"return redis.call("SMEMBERS", KEYS[1])"#;
        let key = user_sessions(uid);
        let empty: &[&str] = &[];
        self.eval(SCRIPT, &[key.as_str()], empty).await
    }

    async fn forget_session(&self, uid: &str, sid: &str) -> Result<(), Self::Error> {
        const SCRIPT: &str = r#"redis.call("SREM", KEYS[1], ARGV[1]) return 1"#;
        let key = user_sessions(uid);
        let _: i64 = self.eval(SCRIPT, &[key.as_str()], &[sid]).await?;
        Ok(())
    }
}
