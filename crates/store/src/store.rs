//! The storage handle: one [`Store`] holding the Valkey cache and the SQL
//! database, both required.
//!
//! Repository traits are implemented on [`Store`] only. Each call goes to the
//! inner part that owns the data; neither inner part is a repository on its
//! own. The inner parts stay private to this crate's modules.

use std::time::Duration;

use bakasync_domain::accounts::{
    AccountStore, ClaimOutcome, NewAccount, PasswordStore, RegisterOutcome, StoredAccount,
};
use bakasync_domain::identities::{
    ClaimOidcOutcome, LinkOutcome, NewOidcAccount, OidcLinkStore, OidcStore, UnlinkOutcome,
};
use bakasync_domain::state::RoomState;

use crate::cli_admin::{AdminStore, CreateResult};
use crate::repos::audit::AuditLog;
use crate::repos::identities::IdentityRepo;
use crate::repos::rooms::{LiveRoomState, RenameOutcome, RoomRegistration, RoomRegistry};
use crate::sql::{SqlStore, SqlStoreError};
use crate::throttle::{ThrottleSnapshot, ThrottleStore};
use crate::valkey;

/// The storage handle. Both parts are required: a Valkey connection and a
/// SQL database. Cheap to clone.
#[derive(Clone, Debug)]
pub struct Store {
    cache: valkey::Store,
    sql: SqlStore,
}

impl Store {
    /// Connect both parts. The SQL part takes the Valkey handle for its
    /// ephemeral halves (sessions, throttles, locks).
    ///
    /// # Errors
    ///
    /// Returns the Valkey or SQL connection failure.
    pub async fn connect(
        valkey_url: &str,
        op_timeout: Duration,
        database_url: &str,
    ) -> Result<Self, SqlStoreError> {
        let cache = valkey::Store::connect_with_timeout(valkey_url, op_timeout).await?;
        let sql = SqlStore::connect(database_url, cache.clone()).await?;
        Ok(Self { cache, sql })
    }

    /// The Valkey half, for ephemeral state (sessions, locks, room pub/sub).
    #[must_use]
    pub fn cache(&self) -> &valkey::Store {
        &self.cache
    }

    /// The SQL half, for durable state.
    #[must_use]
    pub fn sql(&self) -> &SqlStore {
        &self.sql
    }
}

impl AccountStore for Store {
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

impl PasswordStore for Store {
    async fn set_password_hash(&self, uid: &str, hash: &str) -> Result<(), Self::Error> {
        PasswordStore::set_password_hash(&self.sql, uid, hash).await
    }

    async fn track_session(&self, uid: &str, sid: &str) -> Result<(), Self::Error> {
        PasswordStore::track_session(&self.sql, uid, sid).await
    }

    async fn live_session_ids(&self, uid: &str) -> Result<Vec<String>, Self::Error> {
        PasswordStore::live_session_ids(&self.sql, uid).await
    }

    async fn forget_session(&self, uid: &str, sid: &str) -> Result<(), Self::Error> {
        PasswordStore::forget_session(&self.sql, uid, sid).await
    }
}

impl bakasync_domain::accounts::AccountRepo for Store {
    type Error = SqlStoreError;

    async fn create_account(
        &self,
        username: &str,
        password_hash: &str,
    ) -> Result<RegisterOutcome, Self::Error> {
        bakasync_domain::accounts::AccountRepo::create_account(&self.sql, username, password_hash)
            .await
    }

    async fn find_by_username(&self, username: &str) -> Result<Option<StoredAccount>, Self::Error> {
        bakasync_domain::accounts::AccountRepo::find_by_username(&self.sql, username).await
    }

    async fn find_by_uid(&self, uid: &str) -> Result<Option<StoredAccount>, Self::Error> {
        bakasync_domain::accounts::AccountRepo::find_by_uid(&self.sql, uid).await
    }

    async fn set_disabled(&self, uid: &str, disabled: bool) -> Result<(), Self::Error> {
        bakasync_domain::accounts::AccountRepo::set_disabled(&self.sql, uid, disabled).await
    }

    async fn password_hash(&self, uid: &str) -> Result<Option<String>, Self::Error> {
        bakasync_domain::accounts::AccountRepo::password_hash(&self.sql, uid).await
    }

    async fn set_password_hash(&self, uid: &str, hash: &str) -> Result<(), Self::Error> {
        bakasync_domain::accounts::AccountRepo::set_password_hash(&self.sql, uid, hash).await
    }

    async fn set_display_name(
        &self,
        uid: &str,
        display_name: Option<&str>,
    ) -> Result<(), Self::Error> {
        bakasync_domain::accounts::AccountRepo::set_display_name(&self.sql, uid, display_name).await
    }

    async fn delete_account(&self, uid: &str) -> Result<bool, Self::Error> {
        bakasync_domain::accounts::AccountRepo::delete_account(&self.sql, uid).await
    }
}

impl OidcStore for Store {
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

impl OidcLinkStore for Store {
    async fn link_identity(
        &self,
        provider: &str,
        sub: &str,
        uid: &str,
    ) -> Result<LinkOutcome, Self::Error> {
        OidcLinkStore::link_identity(&self.sql, provider, sub, uid).await
    }

    async fn unlink_identity(
        &self,
        provider: &str,
        uid: &str,
    ) -> Result<UnlinkOutcome, Self::Error> {
        OidcLinkStore::unlink_identity(&self.sql, provider, uid).await
    }
}

impl IdentityRepo for Store {
    type Error = SqlStoreError;

    async fn find_identity(
        &self,
        provider: &str,
        sub: &str,
    ) -> Result<Option<String>, Self::Error> {
        IdentityRepo::find_identity(&self.sql, provider, sub).await
    }

    async fn link_identity(
        &self,
        provider: &str,
        sub: &str,
        uid: &str,
    ) -> Result<LinkOutcome, Self::Error> {
        IdentityRepo::link_identity(&self.sql, provider, sub, uid).await
    }

    async fn unlink_identity(
        &self,
        provider: &str,
        uid: &str,
    ) -> Result<UnlinkOutcome, Self::Error> {
        IdentityRepo::unlink_identity(&self.sql, provider, uid).await
    }

    async fn list_identities(&self, uid: &str) -> Result<Vec<String>, Self::Error> {
        IdentityRepo::list_identities(&self.sql, uid).await
    }
}

impl AuditLog for Store {
    type Error = SqlStoreError;

    async fn append_audit(&self, entry_json: &str) -> Result<(), Self::Error> {
        AuditLog::append_audit(&self.sql, entry_json).await
    }

    async fn list_audit(&self, offset: usize, limit: usize) -> Result<Vec<String>, Self::Error> {
        AuditLog::list_audit(&self.sql, offset, limit).await
    }
}

impl RoomRegistry for Store {
    type Error = SqlStoreError;

    async fn register_room(
        &self,
        reg: RoomRegistration<'_>,
    ) -> Result<Option<RoomState>, Self::Error> {
        RoomRegistry::register_room(&self.sql, reg).await
    }

    async fn find_room(&self, slug: &str) -> Result<Option<RoomState>, Self::Error> {
        RoomRegistry::find_room(&self.sql, slug).await
    }

    async fn list_owned_rooms(&self, uid: &str) -> Result<Vec<RoomState>, Self::Error> {
        RoomRegistry::list_owned_rooms(&self.sql, uid).await
    }

    async fn remove_room(&self, room_id: &str) -> Result<(), Self::Error> {
        RoomRegistry::remove_room(&self.sql, room_id).await
    }

    async fn rename_room(
        &self,
        old_slug: &str,
        new_slug: &str,
        now_ms: i64,
    ) -> Result<RenameOutcome, Self::Error> {
        RoomRegistry::rename_room(&self.sql, old_slug, new_slug, now_ms).await
    }

    async fn sweep_candidates(
        &self,
        empty_older_than_ms: i64,
    ) -> Result<Vec<RoomState>, Self::Error> {
        RoomRegistry::sweep_candidates(&self.sql, empty_older_than_ms).await
    }
}

impl LiveRoomState for Store {
    type Error = SqlStoreError;

    async fn live_room_state(&self, slug: &str) -> Result<Option<RoomState>, Self::Error> {
        LiveRoomState::live_room_state(&self.sql, slug).await
    }
}

impl ThrottleStore for Store {
    type Error = SqlStoreError;

    async fn fail_count(&self, key: &str) -> Result<u64, Self::Error> {
        ThrottleStore::fail_count(&self.sql, key).await
    }

    async fn fail_ttl(&self, key: &str) -> Result<Option<i64>, Self::Error> {
        ThrottleStore::fail_ttl(&self.sql, key).await
    }

    async fn record_fail(&self, key: &str, ttl_secs: u64) -> Result<u64, Self::Error> {
        ThrottleStore::record_fail(&self.sql, key, ttl_secs).await
    }

    async fn check_both(
        &self,
        ip_key: &str,
        user_key: &str,
    ) -> Result<ThrottleSnapshot, Self::Error> {
        ThrottleStore::check_both(&self.sql, ip_key, user_key).await
    }

    async fn record_both(
        &self,
        ip_key: &str,
        user_key: &str,
        ttl_secs: u64,
    ) -> Result<(u64, u64), Self::Error> {
        ThrottleStore::record_both(&self.sql, ip_key, user_key, ttl_secs).await
    }
}

impl AdminStore for Store {
    type Error = SqlStoreError;

    async fn find_by_name(&self, username: &str) -> Result<Option<StoredAccount>, Self::Error> {
        AdminStore::find_by_name(&self.sql, username).await
    }

    async fn set_site_role(&self, uid: &str, role: &str) -> Result<(), Self::Error> {
        AdminStore::set_site_role(&self.sql, uid, role).await
    }

    async fn create_admin(
        &self,
        username: &str,
        password_hash: &str,
    ) -> Result<CreateResult, Self::Error> {
        AdminStore::create_admin(&self.sql, username, password_hash).await
    }

    async fn append_audit(&self, entry_json: &str) -> Result<(), Self::Error> {
        AdminStore::append_audit(&self.sql, entry_json).await
    }
}
