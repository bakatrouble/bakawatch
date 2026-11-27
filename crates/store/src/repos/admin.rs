//! Admin repo: the admin view over accounts (SQL), the session index
//! (Valkey), and the room listings. The `admin create` flow and the audit
//! writer live here too, so the CLI and the routes share one repo.

use bakawatch_schema::account::AccountView;
use bakawatch_schema::room::RoomState;
use bakawatch_schema::room::SiteRole;
use sea_orm::Condition;

use super::room_record::load_states;
use crate::repos::accounts::{RegisterOutcome, StoredAccount};
use crate::repos::audit::AuditEntry;
use crate::repos::identities::{ClaimOidcOutcome, NewOidcAccount};
use crate::sql::{SqlStore, SqlStoreError};
use crate::valkey;

/// One OIDC link of an account: the provider and the time it was linked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdentityLink {
    /// Identity provider id.
    pub provider: String,
    /// Link time.
    pub linked_at: time::OffsetDateTime,
}

/// Admin repo: accounts and the admin view over sessions and rooms.
#[derive(Clone, Debug)]
pub struct AdminRepo {
    pub(crate) sql: SqlStore,
    pub(crate) cache: valkey::Store,
}

impl AdminRepo {
    /// Every account row, sorted by lowercase username then uid.
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn list_accounts(&self) -> Result<Vec<AccountView>, SqlStoreError> {
        let mut rows = self.sql.list_accounts().await?;
        rows.sort_by(|a, b| {
            a.username
                .to_lowercase()
                .cmp(&b.username.to_lowercase())
                .then(a.uid.cmp(&b.uid))
        });
        Ok(rows.into_iter().map(StoredAccount::into_view).collect())
    }

    /// Find an account by username (case-insensitive).
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn find_by_name(&self, username: &str) -> Result<Option<AccountView>, SqlStoreError> {
        Ok(self
            .sql
            .find_by_username(username)
            .await?
            .map(StoredAccount::into_view))
    }

    /// Read the account row by uid.
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn find_by_uid(&self, uid: &str) -> Result<Option<AccountView>, SqlStoreError> {
        Ok(self
            .sql
            .find_by_uid(uid)
            .await?
            .map(StoredAccount::into_view))
    }

    /// Create an account with the `user` role.
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn create_account(
        &self,
        username: &str,
        password_hash: &str,
    ) -> Result<RegisterOutcome, SqlStoreError> {
        self.sql.create_account(username, password_hash).await
    }

    /// Create an account as an admin: the claim, then the role overwrite.
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn create_admin(
        &self,
        username: &str,
        password_hash: &str,
    ) -> Result<CreateResult, SqlStoreError> {
        match self.sql.create_account(username, password_hash).await? {
            RegisterOutcome::Created { uid } => {
                self.sql.set_site_role(&uid, SiteRole::Admin).await?;
                Ok(CreateResult::Created { uid })
            }
            RegisterOutcome::NameTaken => Ok(CreateResult::NameTaken),
        }
    }

    /// Overwrite the `site_role` field of `user:{uid}`.
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn set_site_role(&self, uid: &str, role: SiteRole) -> Result<(), SqlStoreError> {
        self.sql.set_site_role(uid, role).await
    }

    /// Overwrite the `disabled` flag of `user:{uid}`.
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn set_disabled(&self, uid: &str, disabled: bool) -> Result<(), SqlStoreError> {
        self.sql.set_disabled(uid, disabled).await
    }

    /// The stored argon2id PHC string; `None` when the row is absent.
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn password_hash(&self, uid: &str) -> Result<Option<String>, SqlStoreError> {
        self.sql.password_hash(uid).await
    }

    /// Overwrite the password hash.
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn set_password_hash(&self, uid: &str, hash: &str) -> Result<(), SqlStoreError> {
        self.sql.set_password_hash(uid, hash).await
    }

    /// Overwrite the display name (`None` clears it).
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn set_display_name(
        &self,
        uid: &str,
        display_name: Option<&str>,
    ) -> Result<(), SqlStoreError> {
        self.sql.set_display_name(uid, display_name).await
    }

    /// Remove the account and its links. `true` when a row was removed.
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn delete_account(&self, uid: &str) -> Result<bool, SqlStoreError> {
        self.sql.delete_account(uid).await
    }

    /// The uid linked to `(provider, sub)`, if any.
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn lookup_identity(
        &self,
        provider: &str,
        sub: &str,
    ) -> Result<Option<String>, SqlStoreError> {
        self.sql.lookup_identity(provider, sub).await
    }

    /// Claim a new OIDC account atomically.
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn claim_oidc_account(
        &self,
        new: NewOidcAccount<'_>,
    ) -> Result<ClaimOidcOutcome, SqlStoreError> {
        self.sql.claim_oidc_account(new).await
    }

    /// The links of `uid` with their link times, oldest first.
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn load_identity_links(&self, uid: &str) -> Result<Vec<IdentityLink>, SqlStoreError> {
        self.sql.load_identity_links(uid).await
    }

    /// The provider names linked to `uid`, sorted.
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn load_identities(&self, uid: &str) -> Result<Vec<String>, SqlStoreError> {
        self.sql.load_identities(uid).await
    }

    /// Append one JSON entry to the audit log (the SQL `audits` table).
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn append_audit(&self, entry: &AuditEntry) -> Result<(), SqlStoreError> {
        self.sql.append_audit(entry).await
    }

    /// One page of audit entries, oldest first.
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn list_audit(
        &self,
        offset: usize,
        limit: usize,
    ) -> Result<Vec<AuditEntry>, SqlStoreError> {
        self.sql.list_audit(offset, limit).await
    }

    /// Live session ids tracked for `uid`.
    ///
    /// # Errors
    ///
    /// A Valkey failure.
    pub async fn live_session_ids(&self, uid: &str) -> Result<Vec<String>, valkey::StoreError> {
        self.cache.session_index_ids(uid).await
    }

    /// Drop `sid` from `uid`'s index; no-op when absent.
    ///
    /// # Errors
    ///
    /// A Valkey failure.
    pub async fn forget_session(&self, uid: &str, sid: &str) -> Result<(), valkey::StoreError> {
        self.cache.session_index_remove(uid, sid).await
    }

    /// Revoke every session of `uid` plus the index in one step, returning
    /// the revoked count.
    ///
    /// # Errors
    ///
    /// A Valkey failure.
    pub async fn revoke_sessions_fast(&self, uid: &str) -> Result<u64, valkey::StoreError> {
        self.cache.revoke_sessions(uid).await
    }

    /// Every room record in slug order, with its live halves merged. A SQL
    /// or Valkey failure fails the call.
    ///
    /// # Errors
    ///
    /// A SQL or Valkey failure.
    pub async fn list_room_states(&self) -> Result<Vec<RoomState>, SqlStoreError> {
        let rows = self.sql.load_durable(Condition::all()).await?;
        load_states(Some(&self.cache), rows).await
    }
}

/// Maximum audit-log entries: the SQL append trims the table to this
/// length so the audit log cannot grow without bound.
pub const AUDIT_ADMIN_MAX_ENTRIES: usize = 10_000;

/// Outcome of creating an admin account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CreateResult {
    /// Name claim, user row, and identities entry written; carries the uid.
    Created {
        /// The claimed uid.
        uid: String,
    },
    /// The name was claimed concurrently; the caller re-reads and promotes.
    NameTaken,
}
