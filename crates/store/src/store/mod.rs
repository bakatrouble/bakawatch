//! The storage handle: [`Store`] holds one repo struct per repository.
//!
//! Each repo struct implements the repository traits and holds the inner
//! handles it needs: the Valkey cache and the SQL database. The inner
//! handles are not fields of [`Store`] and are not public, so callers reach
//! data only through the repos.

use std::time::Duration;

use bakasync_domain::accounts::{
    AccountRepo as AccountRepoTrait, AccountStore, ClaimOutcome, NewAccount, PasswordStore,
    RegisterOutcome, StoredAccount,
};
use bakasync_domain::identities::{
    ClaimOidcOutcome, LinkOutcome, NewOidcAccount, OidcLinkStore, OidcStore, UnlinkOutcome,
};
use bakasync_domain::state::RoomState;

use crate::cli_admin::{AdminStore as AdminStoreTrait, CreateResult};
use crate::repos::audit::AuditLog;
use crate::repos::identities::IdentityRepo;
use crate::repos::rooms::{
    LiveRoomState, RenameOutcome, RoomRegistration, RoomRegistry as RoomRegistryTrait,
};
use crate::sql::{SqlStore, SqlStoreError};
use crate::throttle::{ThrottleSnapshot, ThrottleStore};
use crate::valkey;

mod admin_repo;
mod live;
mod media_cache;
mod media_repo;
pub(crate) mod room_record;
mod sessions;

pub use live::LiveRooms;
pub use media_cache::{Leases, Tokens};
pub use media_repo::MediaCache;
pub use sessions::Sessions;

/// The storage handle: one repo struct per repository. Both backends are
/// required, so the constructor fails when either is unreachable.
#[derive(Clone, Debug)]
pub struct Store {
    /// Accounts, passwords, and the account's live sessions.
    pub accounts: Accounts,
    /// OIDC identities and their links.
    pub identities: Identities,
    /// Durable room registry (SQL rows; reads merge the live half).
    pub rooms: Rooms,
    /// Admin audit log.
    pub audit: Audit,
    /// CLI admin operations.
    pub admin: Admin,
    /// Login throttles (ephemeral, Valkey).
    pub throttles: Throttles,
    /// The room record with its realtime seams: both halves and the CAS.
    pub live: LiveRooms,
    /// Single-flight locks and resolve leases (ephemeral, Valkey).
    pub leases: Leases,
    /// Media proxy tokens (ephemeral, Valkey).
    pub tokens: Tokens,
    /// Local media meta, blocks, viewer capabilities, negative cache.
    pub media: MediaCache,
    /// Session records and the per-user session index (ephemeral, Valkey).
    pub sessions: Sessions,
}

impl Store {
    /// Whether the Valkey half answers a ping (the health probe).
    pub async fn is_healthy(&self) -> bool {
        self.throttles.cache.is_healthy().await
    }

    /// Connect both backends and build the repos.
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
        Ok(Self::build(cache, sql))
    }

    /// Build the repos from already-connected parts (tests and the binary's
    /// admin path share this shape).
    #[cfg(any(test, feature = "test-helpers"))]
    #[must_use]
    pub fn from_parts(cache: valkey::Store, sql: SqlStore) -> Self {
        Self::build(cache, sql)
    }

    fn build(cache: valkey::Store, sql: SqlStore) -> Self {
        Self {
            accounts: Accounts {
                sql: sql.clone(),
                cache: cache.clone(),
            },
            identities: Identities { sql: sql.clone() },
            rooms: Rooms { sql: sql.clone() },
            live: LiveRooms::new(sql.clone(), cache.clone()),
            leases: Leases::new(cache.clone()),
            tokens: Tokens::new(cache.clone()),
            media: MediaCache::new(cache.clone()),
            sessions: Sessions::new(cache.clone()),
            audit: Audit { sql: sql.clone() },
            admin: Admin {
                sql,
                cache: cache.clone(),
            },
            throttles: Throttles { cache },
        }
    }
}

/// Account repo: durable account rows in SQL, live sessions in Valkey.
#[derive(Clone, Debug)]
pub struct Accounts {
    sql: SqlStore,
    cache: valkey::Store,
}

/// OIDC identity repo, durable in SQL.
#[derive(Clone, Debug)]
pub struct Identities {
    sql: SqlStore,
}

/// Durable room registry (SQL). The whole record with its live half is
/// [`LiveRooms`].
#[derive(Clone, Debug)]
pub struct Rooms {
    sql: SqlStore,
}

/// Audit log repo, durable in SQL.
#[derive(Clone, Debug)]
pub struct Audit {
    sql: SqlStore,
}

/// Admin repo: accounts and the admin view over sessions and rooms.
#[derive(Clone, Debug)]
pub struct Admin {
    sql: SqlStore,
    cache: valkey::Store,
}

/// Login throttle repo, ephemeral in Valkey.
#[derive(Clone, Debug)]
pub struct Throttles {
    cache: valkey::Store,
}

impl AccountRepoTrait for Accounts {
    type Error = SqlStoreError;

    async fn create_account(
        &self,
        username: &str,
        password_hash: &str,
    ) -> Result<RegisterOutcome, Self::Error> {
        AccountRepoTrait::create_account(&self.sql, username, password_hash).await
    }

    async fn find_by_username(&self, username: &str) -> Result<Option<StoredAccount>, Self::Error> {
        AccountRepoTrait::find_by_username(&self.sql, username).await
    }

    async fn find_by_uid(&self, uid: &str) -> Result<Option<StoredAccount>, Self::Error> {
        AccountRepoTrait::find_by_uid(&self.sql, uid).await
    }

    async fn set_disabled(&self, uid: &str, disabled: bool) -> Result<(), Self::Error> {
        AccountRepoTrait::set_disabled(&self.sql, uid, disabled).await
    }

    async fn password_hash(&self, uid: &str) -> Result<Option<String>, Self::Error> {
        AccountRepoTrait::password_hash(&self.sql, uid).await
    }

    async fn set_password_hash(&self, uid: &str, hash: &str) -> Result<(), Self::Error> {
        AccountRepoTrait::set_password_hash(&self.sql, uid, hash).await
    }

    async fn set_display_name(
        &self,
        uid: &str,
        display_name: Option<&str>,
    ) -> Result<(), Self::Error> {
        AccountRepoTrait::set_display_name(&self.sql, uid, display_name).await
    }

    async fn delete_account(&self, uid: &str) -> Result<bool, Self::Error> {
        AccountRepoTrait::delete_account(&self.sql, uid).await
    }
}

impl AccountStore for Accounts {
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

impl PasswordStore for Accounts {
    async fn set_password_hash(&self, uid: &str, hash: &str) -> Result<(), Self::Error> {
        PasswordStore::set_password_hash(&self.sql, uid, hash).await
    }

    async fn track_session(&self, uid: &str, sid: &str) -> Result<(), Self::Error> {
        Ok(PasswordStore::track_session(&self.cache, uid, sid).await?)
    }

    async fn live_session_ids(&self, uid: &str) -> Result<Vec<String>, Self::Error> {
        Ok(PasswordStore::live_session_ids(&self.cache, uid).await?)
    }

    async fn forget_session(&self, uid: &str, sid: &str) -> Result<(), Self::Error> {
        Ok(PasswordStore::forget_session(&self.cache, uid, sid).await?)
    }
}

impl OidcStore for Identities {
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

impl AccountStore for Identities {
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

impl OidcLinkStore for Identities {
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

impl IdentityRepo for Identities {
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

impl AuditLog for Audit {
    type Error = SqlStoreError;

    async fn append_audit(&self, entry_json: &str) -> Result<(), Self::Error> {
        AuditLog::append_audit(&self.sql, entry_json).await
    }

    async fn list_audit(&self, offset: usize, limit: usize) -> Result<Vec<String>, Self::Error> {
        AuditLog::list_audit(&self.sql, offset, limit).await
    }
}

impl RoomRegistryTrait for Rooms {
    type Error = SqlStoreError;

    async fn register_room(
        &self,
        reg: RoomRegistration<'_>,
    ) -> Result<Option<RoomState>, Self::Error> {
        RoomRegistryTrait::register_room(&self.sql, reg).await
    }

    async fn find_room(&self, slug: &str) -> Result<Option<RoomState>, Self::Error> {
        RoomRegistryTrait::find_room(&self.sql, slug).await
    }

    async fn list_owned_rooms(&self, uid: &str) -> Result<Vec<RoomState>, Self::Error> {
        RoomRegistryTrait::list_owned_rooms(&self.sql, uid).await
    }

    async fn remove_room(&self, room_id: &str) -> Result<(), Self::Error> {
        RoomRegistryTrait::remove_room(&self.sql, room_id).await
    }

    async fn rename_room(
        &self,
        old_slug: &str,
        new_slug: &str,
        now_ms: i64,
    ) -> Result<RenameOutcome, Self::Error> {
        RoomRegistryTrait::rename_room(&self.sql, old_slug, new_slug, now_ms).await
    }

    async fn sweep_candidates(
        &self,
        empty_older_than_ms: i64,
    ) -> Result<Vec<RoomState>, Self::Error> {
        RoomRegistryTrait::sweep_candidates(&self.sql, empty_older_than_ms).await
    }
}

impl LiveRoomState for Rooms {
    type Error = SqlStoreError;

    async fn live_room_state(&self, slug: &str) -> Result<Option<RoomState>, Self::Error> {
        LiveRoomState::live_room_state(&self.sql, slug).await
    }
}

impl ThrottleStore for Throttles {
    type Error = valkey::StoreError;

    async fn fail_count(&self, key: &str) -> Result<u64, Self::Error> {
        ThrottleStore::fail_count(&self.cache, key).await
    }

    async fn fail_ttl(&self, key: &str) -> Result<Option<i64>, Self::Error> {
        ThrottleStore::fail_ttl(&self.cache, key).await
    }

    async fn record_fail(&self, key: &str, ttl_secs: u64) -> Result<u64, Self::Error> {
        ThrottleStore::record_fail(&self.cache, key, ttl_secs).await
    }

    async fn check_both(
        &self,
        ip_key: &str,
        user_key: &str,
    ) -> Result<ThrottleSnapshot, Self::Error> {
        ThrottleStore::check_both(&self.cache, ip_key, user_key).await
    }

    async fn record_both(
        &self,
        ip_key: &str,
        user_key: &str,
        ttl_secs: u64,
    ) -> Result<(u64, u64), Self::Error> {
        ThrottleStore::record_both(&self.cache, ip_key, user_key, ttl_secs).await
    }
}

impl AdminStoreTrait for Admin {
    type Error = SqlStoreError;

    async fn find_by_name(&self, username: &str) -> Result<Option<StoredAccount>, Self::Error> {
        AdminStoreTrait::find_by_name(&self.sql, username).await
    }

    async fn set_site_role(&self, uid: &str, role: &str) -> Result<(), Self::Error> {
        AdminStoreTrait::set_site_role(&self.sql, uid, role).await
    }

    async fn create_admin(
        &self,
        username: &str,
        password_hash: &str,
    ) -> Result<CreateResult, Self::Error> {
        AdminStoreTrait::create_admin(&self.sql, username, password_hash).await
    }

    async fn append_audit(&self, entry_json: &str) -> Result<(), Self::Error> {
        AdminStoreTrait::append_audit(&self.sql, entry_json).await
    }
}
