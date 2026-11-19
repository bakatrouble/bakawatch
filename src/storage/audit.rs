//! Admin audit log: the `audit:admin` list behind [`AuditLog`].
//!
//! The Valkey implementation wraps the existing A06 append writer
//! ([`AdminStore::append_audit`](crate::cli::admin::AdminStore)) and reads
//! pages back with one `LRANGE`. No Lua script is moved or rewritten here.

use crate::storage::valkey::Store;

/// Durable admin audit records: append entries and list them back paged.
/// Entries are opaque JSON strings (actor, action, target, time); the list
/// is oldest-first, matching the `RPUSH` append order. Valkey types never
/// appear in the signatures.
pub trait AuditLog: Sync {
    /// Backend error; any error fails the request (no silent fallback).
    /// `Send` because handlers hold the error across awaits, and handler
    /// futures must be `Send`.
    type Error: std::fmt::Debug + Send;

    /// Append one JSON entry to `audit:admin` (no TTL; the list stays capped
    /// at the newest entries by the shared append script).
    fn append_audit(
        &self,
        entry_json: &str,
    ) -> impl std::future::Future<Output = Result<(), Self::Error>> + Send;

    /// Audit entries oldest-first: `limit` entries starting at `offset`.
    /// Past the end gives an empty list, never an error.
    fn list_audit(
        &self,
        offset: usize,
        limit: usize,
    ) -> impl std::future::Future<Output = Result<Vec<String>, Self::Error>> + Send;
}

impl AuditLog for Store {
    type Error = crate::storage::valkey::StoreError;

    async fn append_audit(&self, entry_json: &str) -> Result<(), Self::Error> {
        crate::cli::admin::AdminStore::append_audit(self, entry_json).await
    }

    async fn list_audit(&self, offset: usize, limit: usize) -> Result<Vec<String>, Self::Error> {
        // One `LRANGE`; `start > stop` (empty page) reads back empty.
        const SCRIPT: &str = r#"return redis.call("LRANGE", KEYS[1], ARGV[1], ARGV[2])"#;
        let start = (offset as i64).to_string();
        let stop = (offset as i64) + (limit as i64) - 1;
        let stop = stop.to_string();
        let key = crate::storage::valkey::keys::audit_admin();
        self.eval(SCRIPT, &[key], &[start.as_str(), stop.as_str()])
            .await
    }
}
