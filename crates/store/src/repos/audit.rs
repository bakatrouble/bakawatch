//! Audit log repo: the durable admin audit entries in SQL.

use bakawatch_schema::audit::AuditAction;

use crate::sql::{SqlStore, SqlStoreError};

/// One audit entry: who did what to which target, and when (unix seconds).
/// The writer and the reader use this type; the columns hold the same values
/// (the time as a date-time).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuditEntry {
    /// The acting account's id, or `cli` for the command-line tool.
    pub actor: String,
    /// What was done.
    pub action: AuditAction,
    /// What it was done to: an account id or name, or a room id.
    pub target: String,
    /// When it happened (unix seconds).
    pub time_secs: i64,
}

/// Audit log repo, durable in SQL.
#[derive(Clone, Debug)]
pub struct AuditRepo {
    pub(crate) sql: SqlStore,
}

impl AuditRepo {
    /// Append one entry to the audit log (the SQL `audits` table), then trim
    /// the log to its newest entries.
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
}
