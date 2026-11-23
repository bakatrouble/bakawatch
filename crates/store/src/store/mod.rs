//! The storage handle: [`Store`] holds one repo struct per repository.
//!
//! Each repo struct holds the inner handles it needs (the Valkey cache and
//! the SQL database) and exposes its operations as inherent methods. The
//! inner handles are not fields of [`Store`] and are not public, so callers
//! reach data only through the repos.

use std::time::Duration;

use bakawatch_schema::room::RoomState;

use crate::repos::accounts::{RegisterOutcome, StoredAccount};
use crate::repos::identities::{ClaimOidcOutcome, LinkOutcome, NewOidcAccount, UnlinkOutcome};
use crate::repos::rooms::{RenameOutcome, RoomRegistration};
use crate::sql::{SqlStore, SqlStoreError};
use crate::throttle::ThrottleSnapshot;
use crate::valkey;

mod admin_repo;
mod live;
mod media_cache;
mod media_repo;
pub(crate) mod room_record;
mod sessions;

pub use live::LiveRoomsRepo;
pub use media_cache::{LeasesRepo, TokensRepo};
pub use media_repo::MediaCacheRepo;
pub use sessions::SessionsRepo;

/// The storage handle: one repo struct per repository. Both backends are
/// required, so the constructor fails when either is unreachable.
#[derive(Clone, Debug)]
pub struct Store {
    /// Accounts, passwords, and the account's live sessions.
    pub accounts: AccountsRepo,
    /// OIDC identities and their links.
    pub identities: IdentitiesRepo,
    /// Durable room registry (SQL rows; reads merge the live half).
    pub rooms: RoomsRepo,
    /// Admin audit log.
    pub audit: AuditRepo,
    /// CLI admin operations and the admin views over accounts, sessions,
    /// and rooms.
    pub admin: AdminRepo,
    /// Login throttles (ephemeral, Valkey).
    pub throttles: ThrottlesRepo,
    /// The room record with its realtime seams: both halves and the CAS.
    pub live: LiveRoomsRepo,
    /// Single-flight locks and resolve leases (ephemeral, Valkey).
    pub leases: LeasesRepo,
    /// Media proxy tokens (ephemeral, Valkey).
    pub tokens: TokensRepo,
    /// Local media meta, blocks, viewer capabilities, negative cache.
    pub media: MediaCacheRepo,
    /// Session records and the per-user session index (ephemeral, Valkey).
    pub sessions: SessionsRepo,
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
            accounts: AccountsRepo {
                sql: sql.clone(),
                cache: cache.clone(),
            },
            identities: IdentitiesRepo { sql: sql.clone() },
            rooms: RoomsRepo { sql: sql.clone() },
            live: LiveRoomsRepo::new(sql.clone(), cache.clone()),
            leases: LeasesRepo::new(cache.clone()),
            tokens: TokensRepo::new(cache.clone()),
            media: MediaCacheRepo::new(cache.clone()),
            sessions: SessionsRepo::new(cache.clone()),
            audit: AuditRepo { sql: sql.clone() },
            admin: AdminRepo {
                sql,
                cache: cache.clone(),
            },
            throttles: ThrottlesRepo { cache },
        }
    }
}

/// Account repo: durable account rows in SQL, live sessions in Valkey.
#[derive(Clone, Debug)]
pub struct AccountsRepo {
    sql: SqlStore,
    cache: valkey::Store,
}

/// OIDC identity repo, durable in SQL.
#[derive(Clone, Debug)]
pub struct IdentitiesRepo {
    sql: SqlStore,
}

/// Durable room registry (SQL). The whole record with its live half is
/// [`LiveRoomsRepo`].
#[derive(Clone, Debug)]
pub struct RoomsRepo {
    sql: SqlStore,
}

/// Audit log repo, durable in SQL.
#[derive(Clone, Debug)]
pub struct AuditRepo {
    sql: SqlStore,
}

/// Admin repo: accounts and the admin view over sessions and rooms.
#[derive(Clone, Debug)]
pub struct AdminRepo {
    sql: SqlStore,
    cache: valkey::Store,
}

/// Login throttle repo, ephemeral in Valkey.
#[derive(Clone, Debug)]
pub struct ThrottlesRepo {
    cache: valkey::Store,
}

impl AccountsRepo {
    /// Claim `username` and create its row (first claim wins, case
    /// insensitive). See [`SqlStore::create_account`].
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

    /// Find an account by username (case-insensitive).
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn find_by_username(
        &self,
        username: &str,
    ) -> Result<Option<StoredAccount>, SqlStoreError> {
        self.sql.find_by_username(username).await
    }

    /// Read the account row by uid.
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn find_by_uid(&self, uid: &str) -> Result<Option<StoredAccount>, SqlStoreError> {
        self.sql.find_by_uid(uid).await
    }

    /// Overwrite the `disabled` flag.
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

    /// Record `sid` as live for `uid`.
    ///
    /// # Errors
    ///
    /// A Valkey failure.
    pub async fn track_session(&self, uid: &str, sid: &str) -> Result<(), valkey::StoreError> {
        self.cache.session_index_add(uid, sid).await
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
}

impl IdentitiesRepo {
    /// Find the account linked to `(provider, sub)` or create it. See
    /// [`find_or_create_account`](crate::repos::identities::find_or_create_account).
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn find_or_create_account(
        &self,
        preferred_username: Option<&str>,
        sub: &str,
    ) -> Result<
        crate::repos::identities::FindOrCreateOutcome,
        crate::repos::identities::FindOrCreateError<SqlStoreError>,
    > {
        crate::repos::identities::find_or_create_account(&self.sql, preferred_username, sub).await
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

    /// The provider names linked to `uid`, sorted.
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn load_identities(&self, uid: &str) -> Result<Vec<String>, SqlStoreError> {
        self.sql.load_identities(uid).await
    }

    /// Read the account row by uid (the OIDC find-or-create flow).
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn load_account(&self, uid: &str) -> Result<Option<StoredAccount>, SqlStoreError> {
        self.sql.load_account(uid).await
    }

    /// Claim a name, uid, and identity for a new OIDC account atomically.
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

    /// Attach `(provider, sub)` to `uid`.
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn link_identity(
        &self,
        provider: &str,
        sub: &str,
        uid: &str,
    ) -> Result<LinkOutcome, SqlStoreError> {
        self.sql.link_identity(provider, sub, uid).await
    }

    /// Detach `provider` from `uid`.
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn unlink_identity(
        &self,
        provider: &str,
        uid: &str,
    ) -> Result<UnlinkOutcome, SqlStoreError> {
        self.sql.unlink_identity(provider, uid).await
    }
}

impl RoomsRepo {
    /// Register a room in the durable registry.
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn register_room(
        &self,
        reg: RoomRegistration<'_>,
    ) -> Result<Option<RoomState>, SqlStoreError> {
        self.sql.register_room(reg).await
    }

    /// The durable room with this slug, merged with its live half.
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn find_room(&self, slug: &str) -> Result<Option<RoomState>, SqlStoreError> {
        self.sql.find_room(slug).await
    }

    /// Rooms owned by `uid`, merged with their live halves.
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn list_owned_rooms(&self, uid: &str) -> Result<Vec<RoomState>, SqlStoreError> {
        self.sql.list_owned_rooms(uid).await
    }

    /// Remove a room's registry row.
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn remove_room(&self, room_id: &str) -> Result<(), SqlStoreError> {
        self.sql.remove_room(room_id).await
    }

    /// Rename a room's slug in the registry.
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn rename_room(
        &self,
        old_slug: &str,
        new_slug: &str,
        now_ms: i64,
    ) -> Result<RenameOutcome, SqlStoreError> {
        self.sql.rename_room(old_slug, new_slug, now_ms).await
    }

    /// Rooms empty for at least `empty_older_than_ms`.
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn sweep_candidates(
        &self,
        empty_older_than_ms: i64,
    ) -> Result<Vec<RoomState>, SqlStoreError> {
        self.sql.sweep_candidates(empty_older_than_ms).await
    }

    /// The live room state for `slug`.
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn live_room_state(&self, slug: &str) -> Result<Option<RoomState>, SqlStoreError> {
        self.sql.live_room_state(slug).await
    }
}

impl AuditRepo {
    /// Append one JSON entry to `audit:admin`.
    ///
    /// # Errors
    ///
    /// A SQL failure.
    pub async fn append_audit(&self, entry_json: &str) -> Result<(), SqlStoreError> {
        self.sql.append_audit(entry_json).await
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
    ) -> Result<Vec<String>, SqlStoreError> {
        self.sql.list_audit(offset, limit).await
    }
}

impl ThrottlesRepo {
    /// Current failure count; missing or expired keys read as zero.
    ///
    /// # Errors
    ///
    /// A Valkey failure (the caller denies, fail-closed).
    pub async fn fail_count(&self, key: &str) -> Result<u64, valkey::StoreError> {
        self.cache.fail_count(key).await
    }

    /// Remaining TTL in seconds, if the key has one.
    ///
    /// # Errors
    ///
    /// A Valkey failure.
    pub async fn fail_ttl(&self, key: &str) -> Result<Option<i64>, valkey::StoreError> {
        self.cache.fail_ttl(key).await
    }

    /// Atomically increment, setting the TTL only on creation.
    ///
    /// # Errors
    ///
    /// A Valkey failure.
    pub async fn record_fail(&self, key: &str, ttl_secs: u64) -> Result<u64, valkey::StoreError> {
        self.cache.record_fail(key, ttl_secs).await
    }

    /// One-shot read of both failure counters plus their TTLs.
    ///
    /// # Errors
    ///
    /// A Valkey failure.
    pub async fn check_both(
        &self,
        ip_key: &str,
        user_key: &str,
    ) -> Result<ThrottleSnapshot, valkey::StoreError> {
        self.cache.check_both(ip_key, user_key).await
    }

    /// Atomically bump both counters, returning `(ip, user)`.
    ///
    /// # Errors
    ///
    /// A Valkey failure.
    pub async fn record_both(
        &self,
        ip_key: &str,
        user_key: &str,
        ttl_secs: u64,
    ) -> Result<(u64, u64), valkey::StoreError> {
        self.cache.record_both(ip_key, user_key, ttl_secs).await
    }
}
