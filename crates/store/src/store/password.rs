//! Session-index methods on [`Store`](crate::valkey::Store).

use crate::valkey::USER_SESSIONS_TTL_SECS;
use crate::valkey::keys::user_sessions;
use crate::valkey::scripts::{INDEX_SREM_SCRIPT, SESSION_INDEX_IDS_SCRIPT, TRACK_SESSION_SCRIPT};
use crate::valkey::{Store, StoreError};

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
        let key = user_sessions(uid);
        let empty: &[&str] = &[];
        self.eval(SESSION_INDEX_IDS_SCRIPT, &[key.as_str()], empty)
            .await
    }

    /// Drop `sid` from `uid`'s index; no-op when absent.
    pub(crate) async fn session_index_remove(
        &self,
        uid: &str,
        sid: &str,
    ) -> Result<(), StoreError> {
        let key = user_sessions(uid);
        let _: i64 = self
            .eval(INDEX_SREM_SCRIPT, &[key.as_str()], &[sid])
            .await?;
        Ok(())
    }
}
