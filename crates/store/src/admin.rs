//! Admin backend operations: the account listing (SQL) and the one-step
//! session revocation (Valkey). The admin repo ([`crate::repos::AdminRepo`])
//! forwards to these.
//!
//! Revocation deletes through the `user:{uid}:sessions` index shared with
//! the A05 password change.

use crate::repos::accounts::StoredAccount;
use crate::sql::{SqlStore, SqlStoreError};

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
                created_at: crate::sql::instants::to_secs(row.created_at).to_string(),
            })
            .collect())
    }
}
