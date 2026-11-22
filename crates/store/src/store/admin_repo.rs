//! Admin repo: the admin view over accounts (SQL), the session index, and the
//! live room index (Valkey), behind [`AdminBackend`].

use bakasync_domain::accounts::{AccountStore, ClaimOutcome, NewAccount, StoredAccount};
use bakasync_domain::identities::{ClaimOidcOutcome, NewOidcAccount, OidcStore};
use bakasync_domain::state::RoomState;

use super::Admin;
use crate::admin::AdminBackend;
use crate::repos::audit::AuditLog;
use crate::sql::SqlStoreError;
use bakasync_domain::accounts::{AccountRepo, RegisterOutcome};

impl AccountStore for Admin {
    type Error = SqlStoreError;

    async fn claim_account(&self, new: NewAccount<'_>) -> Result<ClaimOutcome, Self::Error> {
        AccountStore::claim_account(&self.sql, new).await
    }

    async fn lookup_uid(&self, name_key: &str) -> Result<Option<String>, Self::Error> {
        AccountStore::lookup_uid(&self.sql, name_key).await
    }

    async fn load_account(&self, uid: &str) -> Result<Option<StoredAccount>, Self::Error> {
        AccountStore::load_account(&self.sql, uid).await
    }
}

impl OidcStore for Admin {
    async fn lookup_identity(
        &self,
        provider: &str,
        sub: &str,
    ) -> Result<Option<String>, Self::Error> {
        OidcStore::lookup_identity(&self.sql, provider, sub).await
    }

    async fn claim_oidc_account(
        &self,
        new: NewOidcAccount<'_>,
    ) -> Result<ClaimOidcOutcome, Self::Error> {
        OidcStore::claim_oidc_account(&self.sql, new).await
    }

    async fn load_identities(&self, uid: &str) -> Result<Vec<String>, Self::Error> {
        OidcStore::load_identities(&self.sql, uid).await
    }
}

impl AdminBackend for Admin {
    async fn list_accounts(&self) -> Result<Vec<StoredAccount>, Self::Error> {
        // Same order as the Valkey scan: lowercase username, then uid.
        let mut rows = AdminBackend::list_accounts(&self.sql).await?;
        rows.sort_by(|a, b| {
            a.username
                .to_lowercase()
                .cmp(&b.username.to_lowercase())
                .then(a.uid.cmp(&b.uid))
        });
        Ok(rows)
    }

    async fn set_site_role(&self, uid: &str, role: &str) -> Result<(), Self::Error> {
        AdminBackend::set_site_role(&self.sql, uid, role).await
    }

    async fn set_disabled(&self, uid: &str, disabled: bool) -> Result<(), Self::Error> {
        AdminBackend::set_disabled(&self.sql, uid, disabled).await
    }

    async fn live_session_ids(&self, uid: &str) -> Result<Vec<String>, Self::Error> {
        Ok(AdminBackend::live_session_ids(&self.cache, uid).await?)
    }

    async fn forget_session(&self, uid: &str, sid: &str) -> Result<(), Self::Error> {
        Ok(AdminBackend::forget_session(&self.cache, uid, sid).await?)
    }

    async fn revoke_sessions_fast(&self, uid: &str) -> Result<Option<u64>, Self::Error> {
        Ok(AdminBackend::revoke_sessions_fast(&self.cache, uid).await?)
    }

    async fn append_audit(&self, entry_json: &str) -> Result<(), Self::Error> {
        AdminBackend::append_audit(&self.sql, entry_json).await
    }

    async fn list_room_states(&self) -> Result<Vec<RoomState>, Self::Error> {
        // The durable rows are the room list; each merges its live half.
        let mut rooms = Vec::new();
        for record in super::room_record::durable_list_all(self.sql.db()).await? {
            rooms.push(self.merge_live(record).await?);
        }
        Ok(rooms)
    }

    async fn list_owned_room_states(&self, uid: &str) -> Result<Vec<RoomState>, Self::Error> {
        let mut rooms = Vec::new();
        for record in super::room_record::durable_list_owned(self.sql.db(), uid).await? {
            rooms.push(self.merge_live(record).await?);
        }
        Ok(rooms)
    }
}

impl AccountRepo for Admin {
    type Error = SqlStoreError;

    async fn create_account(
        &self,
        username: &str,
        password_hash: &str,
    ) -> Result<RegisterOutcome, Self::Error> {
        AccountRepo::create_account(&self.sql, username, password_hash).await
    }

    async fn find_by_username(&self, username: &str) -> Result<Option<StoredAccount>, Self::Error> {
        AccountRepo::find_by_username(&self.sql, username).await
    }

    async fn find_by_uid(&self, uid: &str) -> Result<Option<StoredAccount>, Self::Error> {
        AccountRepo::find_by_uid(&self.sql, uid).await
    }

    async fn set_disabled(&self, uid: &str, disabled: bool) -> Result<(), Self::Error> {
        AccountRepo::set_disabled(&self.sql, uid, disabled).await
    }

    async fn password_hash(&self, uid: &str) -> Result<Option<String>, Self::Error> {
        AccountRepo::password_hash(&self.sql, uid).await
    }

    async fn set_password_hash(&self, uid: &str, hash: &str) -> Result<(), Self::Error> {
        AccountRepo::set_password_hash(&self.sql, uid, hash).await
    }

    async fn set_display_name(
        &self,
        uid: &str,
        display_name: Option<&str>,
    ) -> Result<(), Self::Error> {
        AccountRepo::set_display_name(&self.sql, uid, display_name).await
    }

    async fn delete_account(&self, uid: &str) -> Result<bool, Self::Error> {
        AccountRepo::delete_account(&self.sql, uid).await
    }
}

impl AuditLog for Admin {
    type Error = SqlStoreError;

    async fn append_audit(&self, entry_json: &str) -> Result<(), Self::Error> {
        AuditLog::append_audit(&self.sql, entry_json).await
    }

    async fn list_audit(&self, offset: usize, limit: usize) -> Result<Vec<String>, Self::Error> {
        AuditLog::list_audit(&self.sql, offset, limit).await
    }
}

impl Admin {
    /// Merge a durable row with its live half.
    async fn merge_live(
        &self,
        record: bakasync_domain::state_split::DurableRoom,
    ) -> Result<RoomState, SqlStoreError> {
        let ephemeral = super::room_record::ephemeral_load(&self.cache, &record.room_id).await?;
        Ok(super::room_record::merged(record, ephemeral))
    }
}
