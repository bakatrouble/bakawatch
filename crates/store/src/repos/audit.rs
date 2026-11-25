//! Audit log repo: the durable admin audit entries in SQL.

use crate::sql::{SqlStore, SqlStoreError};

/// Audit log repo, durable in SQL.
#[derive(Clone, Debug)]
pub struct AuditRepo {
    pub(crate) sql: SqlStore,
}

impl AuditRepo {
    /// Append one JSON entry to the audit log (the SQL `audits` table).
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
