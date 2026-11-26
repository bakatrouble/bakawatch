//! CLI admin constants and outcome types: the site-role and audit constants,
//! and the `admin create` outcome. The `admin create` decision logic
//! (`ensure_admin`) lives in the binary (`bakawatch_auth::admin::create`) and calls
//! the admin repo.

use crate::sql::entities::enums::SiteRoleDb;
use crate::sql::{SqlStore, SqlStoreError};

/// Site role written by the `admin create` command.
pub const SITE_ROLE_ADMIN: &str = "admin";
/// Maximum audit-log entries: the SQL append trims the table to this
/// length so the audit log cannot grow without bound.
pub const AUDIT_ADMIN_MAX_ENTRIES: usize = 10_000;

/// Current Unix time in seconds, for audit entries. Shared by the `admin
/// create` flow and the route-layer audit writer so both stamp the same
/// clock.
#[must_use]
pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Outcome of creating an admin account.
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

impl SqlStore {
    pub(crate) async fn set_site_role(&self, uid: &str, role: &str) -> Result<(), SqlStoreError> {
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
        active.site_role = Set(SiteRoleDb::try_from(role)?);
        active.update(self.db()).await?;
        Ok(())
    }
}
