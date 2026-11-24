//! The storage handle: [`Store`] holds one repo struct per repository.
//!
//! Each repo struct holds the inner handles it needs (the Valkey cache and
//! the SQL database) and exposes its operations as inherent methods. The
//! inner handles are not fields of [`Store`] and are not public, so callers
//! reach data only through the repos.

pub(crate) mod admin;
pub(crate) mod leases;
pub mod ops;
pub(crate) mod password;
pub(crate) mod throttle;
pub(crate) mod tokens;

use std::time::Duration;

use crate::repos::{
    AccountsRepo, AdminRepo, AuditRepo, IdentitiesRepo, LeasesRepo, LiveRoomsRepo, MediaCacheRepo,
    RoomsRepo, SessionsRepo, ThrottlesRepo, TokensRepo,
};
use crate::sql::{SqlStore, SqlStoreError};
use crate::valkey;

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
