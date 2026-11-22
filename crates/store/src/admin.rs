//! Admin seams: accounts ([`AdminBackend`], SQL), live sessions
//! ([`AdminSessions`], Valkey), and room listings ([`AdminRoomList`], the
//! durable registry). Splitting them keeps each backend to what it owns.
//!
//! The audit append delegates to the A06 writer
//! ([`AdminStore`](crate::cli_admin::AdminStore)), not a second one, and
//! revocation deletes through the `user:{uid}:sessions` index shared with
//! the A05 password change.

use crate::cli_admin::AdminStore;
use crate::sql::{SqlStore, SqlStoreError};
use crate::valkey::Store;
use crate::valkey::keys::user_sessions;
use bakasync_domain::accounts::AccountRepo;
use bakasync_domain::accounts::{AccountStore, StoredAccount};
use bakasync_domain::identities::OidcStore;
use bakasync_domain::state::RoomState;

/// Account reads and writes the admin endpoints need. Implemented by
/// [`SqlStore`] and by the [`Admin`](crate::store::Admin) repo that wraps it.
pub trait AdminBackend: AccountStore + OidcStore {
    /// Every account row, sorted by lowercase username then uid.
    fn list_accounts(&self)
    -> impl Future<Output = Result<Vec<StoredAccount>, Self::Error>> + Send;
    /// Overwrite the `site_role` field of `user:{uid}`.
    fn set_site_role(
        &self,
        uid: &str,
        role: &str,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    /// Overwrite the `disabled` flag of `user:{uid}`.
    fn set_disabled(
        &self,
        uid: &str,
        disabled: bool,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    /// Append one JSON entry to `audit:admin` (the A06 writer for [`Store`]).
    fn append_audit(
        &self,
        entry_json: &str,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
}

/// The live session index behind admin revocation: the `user:{uid}:sessions`
/// set shared with the A05 password change. Ephemeral, so Valkey owns it.
pub trait AdminSessions: Sync {
    /// Backend error; surfaces as an internal failure.
    type Error: std::fmt::Debug + Send;

    /// Live session ids tracked for `uid`.
    fn live_session_ids(
        &self,
        uid: &str,
    ) -> impl Future<Output = Result<Vec<String>, Self::Error>> + Send;

    /// Drop `sid` from `uid`'s index; no-op when absent.
    fn forget_session(
        &self,
        uid: &str,
        sid: &str,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;

    /// Revoke every session of `uid` plus the index in one step, returning
    /// the revoked count. The default is `None` (no fast path) and the
    /// caller loops; a Valkey-backed store runs one Lua script.
    fn revoke_sessions_fast(
        &self,
        uid: &str,
    ) -> impl Future<Output = Result<Option<u64>, Self::Error>> + Send {
        async move {
            let _ = uid;
            Ok(None)
        }
    }
}

/// Room listings behind the admin endpoints: the durable registry rows,
/// each merged with its live half.
pub trait AdminRoomList: Sync {
    /// Backend error; any error fails the page.
    type Error: std::fmt::Debug + Send;

    /// Every room record, in no particular order, with the live half merged.
    /// Unreadable rows are skipped with a warning, never failing the page.
    fn list_room_states(&self) -> impl Future<Output = Result<Vec<RoomState>, Self::Error>> + Send;
}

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

impl AdminSessions for Store {
    type Error = crate::valkey::StoreError;

    async fn live_session_ids(&self, uid: &str) -> Result<Vec<String>, Self::Error> {
        self.session_index_ids(uid).await
    }

    async fn forget_session(&self, uid: &str, sid: &str) -> Result<(), Self::Error> {
        self.session_index_remove(uid, sid).await
    }

    #[allow(clippy::cast_sign_loss)] // DEL count clamped non-negative above; never negative.
    async fn revoke_sessions_fast(&self, uid: &str) -> Result<Option<u64>, Self::Error> {
        // One round trip: DEL every member's `session:{sid}` record, then
        // the index. Stale members cost a no-op DEL and still leave.
        let key = user_sessions(uid);
        let count: i64 = self
            .eval(REVOKE_SESSIONS_SCRIPT, &[key.as_str()], &[])
            .await?;
        Ok(Some(count.max(0) as u64))
    }
}

impl AdminBackend for SqlStore {
    async fn list_accounts(&self) -> Result<Vec<StoredAccount>, Self::Error> {
        use sea_orm::entity::prelude::*;

        use crate::sql::account;

        // Same order as the Valkey scan: lowercase username, then uid.
        let mut rows: Vec<StoredAccount> = account::Entity::find()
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
            .collect();
        rows.sort_by(|a, b| {
            a.username
                .to_lowercase()
                .cmp(&b.username.to_lowercase())
                .then(a.uid.cmp(&b.uid))
        });
        Ok(rows)
    }

    async fn set_site_role(&self, uid: &str, role: &str) -> Result<(), Self::Error> {
        AdminStore::set_site_role(self, uid, role).await
    }

    async fn set_disabled(&self, uid: &str, disabled: bool) -> Result<(), Self::Error> {
        AccountRepo::set_disabled(self, uid, disabled).await
    }

    async fn append_audit(&self, entry_json: &str) -> Result<(), Self::Error> {
        crate::sql::audit_log::append_entry(self.db(), entry_json).await
    }
}

impl AdminSessions for SqlStore {
    type Error = SqlStoreError;

    async fn live_session_ids(&self, uid: &str) -> Result<Vec<String>, Self::Error> {
        Ok(AdminSessions::live_session_ids(self.valkey()?, uid).await?)
    }

    async fn forget_session(&self, uid: &str, sid: &str) -> Result<(), Self::Error> {
        Ok(AdminSessions::forget_session(self.valkey()?, uid, sid).await?)
    }

    // No fast path: the SQL store keeps no session records of its own, so
    // the caller loops over the live ids and deletes through its session
    // store.
}
