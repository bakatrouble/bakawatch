//! CLI admin backend seam: [`AdminStore`] plus the Valkey and SQL
//! implementations.
//!
//! Moved from the monolith (SYNC-205 step 4): the trait, its outcome type,
//! the site-role and audit constants, and the append script used to live at
//! `crate::cli::admin`, the Valkey impl beside them, and the SQL impl in the
//! SQL `accounts` module. All five move here together so both backends stop
//! reaching back into the monolith; the monolith re-exports them from the
//! original `cli::admin` path. The `admin create` decision logic
//! (`ensure_admin`) stays in the monolith, generic over [`AdminStore`].

use bakasync_domain::accounts::{RegisterOutcome, StoredAccount};

use crate::sql::{SqlStore, SqlStoreError};
use crate::valkey::{Store, keys};

/// Site role written by the `admin create` command (`PLAN.md` §2.10).
pub const SITE_ROLE_ADMIN: &str = "admin";
/// Maximum `audit:admin` entries: the append script trims the list to this
/// length so the audit log cannot grow without bound. Mirrored by the
/// fake backend so tests observe the same cap.
pub const AUDIT_ADMIN_MAX_ENTRIES: usize = 10_000;

/// Current Unix time in seconds, for audit entries. Shared by the `admin
/// create` flow and the route-layer audit writer so both stamp the same
/// clock (moved here in SYNC-208 step 7 with the API split).
#[must_use]
pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Append one JSON entry to `audit:admin` and keep only the newest
/// [`AUDIT_ADMIN_MAX_ENTRIES`], in one Lua step (one round trip). The
/// `LTRIM -10000 -1` bounds are literals matching the constant above: they
/// drop the oldest entries, never the newest.
#[doc(hidden)]
pub const AUDIT_APPEND_SCRIPT: &str = r#"redis.call("RPUSH", KEYS[1], ARGV[1])
redis.call("LTRIM", KEYS[1], -10000, -1)
return 1"#;

/// Backend for the `admin create` flow: account lookup/creation plus the
/// `audit:admin` append.
pub trait AdminStore: Sync {
    /// Backend error; surfaced as exit code 1 (never silent).
    type Error: std::fmt::Debug + Send;
    /// Find an account by username (case-insensitive).
    fn find_by_name(
        &self,
        username: &str,
    ) -> impl Future<Output = Result<Option<StoredAccount>, Self::Error>> + Send;
    /// Overwrite the `site_role` field of `user:{uid}`.
    fn set_site_role(
        &self,
        uid: &str,
        role: &str,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    /// Create an account as an admin; [`CreateResult::NameTaken`] when the
    /// (case-insensitive) name lost a concurrent claim.
    fn create_admin(
        &self,
        username: &str,
        password_hash: &str,
    ) -> impl Future<Output = Result<CreateResult, Self::Error>> + Send;
    /// Append one JSON entry to `audit:admin` (no TTL).
    fn append_audit(
        &self,
        entry_json: &str,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
}

/// Outcome of [`AdminStore::create_admin`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CreateResult {
    /// Name claim, user row, and identities entry written; carries the uid.
    Created {
        /// The claimed uid (also stored under `user:name:{lowercase}`).
        uid: String,
    },
    /// The name was claimed concurrently; the caller re-reads and promotes.
    NameTaken,
}

impl AdminStore for Store {
    type Error = crate::valkey::StoreError;

    async fn find_by_name(&self, username: &str) -> Result<Option<StoredAccount>, Self::Error> {
        bakasync_domain::accounts::find_account_by_name(self, username).await
    }

    async fn set_site_role(&self, uid: &str, role: &str) -> Result<(), Self::Error> {
        self.hset(&keys::user(uid), "site_role", role).await
    }

    async fn create_admin(
        &self,
        username: &str,
        password_hash: &str,
    ) -> Result<CreateResult, Self::Error> {
        // Reuse the A01 atomic claim (which always writes role `user`),
        // then overwrite the role on the fresh row: HTTP auth reads the row
        // per request, so the gap is not observable as a login.
        match bakasync_domain::accounts::register_account(self, username, password_hash).await? {
            RegisterOutcome::Created { uid } => {
                self.hset(&keys::user(&uid), "site_role", SITE_ROLE_ADMIN)
                    .await?;
                Ok(CreateResult::Created { uid })
            }
            RegisterOutcome::NameTaken => Ok(CreateResult::NameTaken),
        }
    }

    async fn append_audit(&self, entry_json: &str) -> Result<(), Self::Error> {
        self.eval::<i64>(AUDIT_APPEND_SCRIPT, &[keys::audit_admin()], &[entry_json])
            .await
            .map(|_| ())
    }
}

impl AdminStore for SqlStore {
    type Error = SqlStoreError;

    async fn find_by_name(&self, username: &str) -> Result<Option<StoredAccount>, Self::Error> {
        bakasync_domain::accounts::find_account_by_name(self, username).await
    }

    async fn set_site_role(&self, uid: &str, role: &str) -> Result<(), Self::Error> {
        use sea_orm::entity::prelude::*;
        use sea_orm::{IntoActiveModel, Set};

        use crate::sql::account;

        let Some(row) = account::Entity::find_by_id(uid.to_owned())
            .one(self.db())
            .await?
        else {
            return Ok(());
        };
        let mut active = row.into_active_model();
        active.site_role = Set(role.to_owned());
        active.update(self.db()).await?;
        Ok(())
    }

    async fn create_admin(
        &self,
        username: &str,
        password_hash: &str,
    ) -> Result<CreateResult, Self::Error> {
        // Same shape as the Valkey impl: the A01 atomic claim (which always
        // writes role `user`), then the role overwrite on the fresh row.
        match bakasync_domain::accounts::register_account(self, username, password_hash).await? {
            RegisterOutcome::Created { uid } => {
                self.set_site_role(&uid, SITE_ROLE_ADMIN).await?;
                Ok(CreateResult::Created { uid })
            }
            RegisterOutcome::NameTaken => Ok(CreateResult::NameTaken),
        }
    }

    async fn append_audit(&self, entry_json: &str) -> Result<(), Self::Error> {
        crate::sql::audit_log::append_entry(self.db(), entry_json).await
    }
}
