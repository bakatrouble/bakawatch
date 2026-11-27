//! Admin audit log on SQL for [`SqlStore`].
//!
//! Appends are `INSERT`s ordered by the autoincrement id (oldest-first,
//! like the Valkey `RPUSH` list); the same
//! [`AUDIT_ADMIN_MAX_ENTRIES`](crate::cli_admin::AUDIT_ADMIN_MAX_ENTRIES)
//! cap as the Valkey trim script drops the oldest rows past the cap.

use sea_orm::entity::prelude::*;
use sea_orm::{DatabaseConnection, QueryOrder, QuerySelect};

use super::entities::audit;
use super::{SqlStore, SqlStoreError};
use crate::repos::audit::AuditEntry;

/// Insert one entry and trim the table to the newest
/// [`AUDIT_ADMIN_MAX_ENTRIES`](crate::cli_admin::AUDIT_ADMIN_MAX_ENTRIES)
/// rows. Shared by the audit log and the admin writers.
pub(crate) async fn append_entry(
    db: &DatabaseConnection,
    entry: &AuditEntry,
) -> Result<(), SqlStoreError> {
    let row = audit::ActiveModel::from(entry);
    audit::Entity::insert(row).exec(db).await?;
    let trim = format!(
        "DELETE FROM audits WHERE id NOT IN (SELECT id FROM audits ORDER BY id DESC LIMIT {})",
        crate::cli_admin::AUDIT_ADMIN_MAX_ENTRIES
    );
    db.execute_unprepared(&trim).await?;
    Ok(())
}

impl SqlStore {
    pub(crate) async fn append_audit(&self, entry: &AuditEntry) -> Result<(), SqlStoreError> {
        append_entry(&self.db, entry).await
    }

    pub(crate) async fn list_audit(
        &self,
        offset: usize,
        limit: usize,
    ) -> Result<Vec<AuditEntry>, SqlStoreError> {
        Ok(audit::Entity::find()
            .order_by_asc(audit::Column::Id)
            .offset(offset as u64)
            .limit(limit as u64)
            .all(&self.db)
            .await?
            .into_iter()
            .map(AuditEntry::from)
            .collect())
    }
}
