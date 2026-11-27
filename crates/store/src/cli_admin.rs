//! CLI admin constants and outcome types: the audit bound and the
//! `admin create` outcome. The `admin create` decision logic (`ensure_admin`)
//! lives in the binary (`bakawatch_auth::admin::create`) and calls the admin
//! repo; the account writes it needs sit with the account rows.

/// Maximum audit-log entries: the SQL append trims the table to this
/// length so the audit log cannot grow without bound.
pub const AUDIT_ADMIN_MAX_ENTRIES: usize = 10_000;

/// Outcome of creating an admin account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CreateResult {
    /// Name claim, user row, and identities entry written; carries the uid.
    Created {
        /// The claimed uid.
        uid: String,
    },
    /// The name was claimed concurrently; the caller re-reads and promotes.
    NameTaken,
}
