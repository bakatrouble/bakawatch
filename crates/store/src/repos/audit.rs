//! Admin audit log: the `audit:admin` list behind [`AuditLog`].
//!
//! The Valkey implementation appends with the shared
//! [`AUDIT_APPEND_SCRIPT`](crate::cli_admin::AUDIT_APPEND_SCRIPT)
//! (one `RPUSH` plus the cap trim, in one Lua step) and reads pages back
//! with one `LRANGE`.

use crate::cli_admin::AUDIT_APPEND_SCRIPT;
use crate::valkey::Store;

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
    type Error = crate::valkey::StoreError;

    async fn append_audit(&self, entry_json: &str) -> Result<(), Self::Error> {
        self.eval::<i64>(
            AUDIT_APPEND_SCRIPT,
            &[crate::valkey::keys::audit_admin()],
            &[entry_json],
        )
        .await
        .map(|_| ())
    }

    async fn list_audit(&self, offset: usize, limit: usize) -> Result<Vec<String>, Self::Error> {
        // One `LRANGE`; `start > stop` (empty page) reads back empty.
        const SCRIPT: &str = r#"return redis.call("LRANGE", KEYS[1], ARGV[1], ARGV[2])"#;
        // Offsets past the end read back empty (the documented page shape);
        // absurd values saturate instead of wrapping into negative indexes.
        let Ok(start) = i64::try_from(offset) else {
            return Ok(Vec::new());
        };
        let Ok(limit) = i64::try_from(limit) else {
            return Ok(Vec::new());
        };
        let stop = start.saturating_add(limit).saturating_sub(1).to_string();
        let start = start.to_string();
        let key = crate::valkey::keys::audit_admin();
        self.eval(SCRIPT, &[key], &[start.as_str(), stop.as_str()])
            .await
    }
}
