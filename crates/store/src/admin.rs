//! Admin backend operations: the account listing (SQL) and the one-step
//! session revocation (Valkey). The admin repo ([`crate::store::AdminRepo`])
//! forwards to these.
//!
//! Revocation deletes through the `user:{uid}:sessions` index shared with
//! the A05 password change.

use crate::repos::accounts::StoredAccount;
use crate::sql::{SqlStore, SqlStoreError};
use crate::valkey::Store;
use crate::valkey::keys::user_sessions;

/// Session-revocation sweep: `DEL` every member's `session:{sid}` record,
/// then the index. Stale members cost a no-op `DEL` and still leave.
/// Returns the member count.
#[doc(hidden)]
pub const REVOKE_SESSIONS_SCRIPT: &str = r#"local members = redis.call("SMEMBERS", KEYS[1])
for _, sid in ipairs(members) do
  redis.call("DEL", NS .. "session:" .. sid)
end
redis.call("DEL", KEYS[1])
return #members"#;

impl Store {
    /// Revoke every session of `uid` plus the index in one round trip,
    /// returning the revoked count.
    #[allow(clippy::cast_sign_loss)] // DEL count clamped non-negative above; never negative.
    pub(crate) async fn revoke_sessions(
        &self,
        uid: &str,
    ) -> Result<u64, crate::valkey::StoreError> {
        let key = user_sessions(uid);
        let count: i64 = self
            .eval(REVOKE_SESSIONS_SCRIPT, &[key.as_str()], &[])
            .await?;
        Ok(count.max(0) as u64)
    }
}

impl SqlStore {
    /// Every account row, unsorted (the repo sorts).
    pub(crate) async fn list_accounts(&self) -> Result<Vec<StoredAccount>, SqlStoreError> {
        use sea_orm::entity::prelude::*;

        use crate::sql::account;

        Ok(account::Entity::find()
            .all(self.db())
            .await?
            .into_iter()
            .map(|row| StoredAccount {
                uid: row.uid,
                username: row.username,
                display_name: row.display_name.filter(|s| !s.is_empty()),
                password_hash: row.password_hash,
                site_role: row.site_role,
                disabled: row.disabled,
                created_at: row.created_at,
            })
            .collect())
    }
}
