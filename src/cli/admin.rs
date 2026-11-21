//! `admin create` bootstrap (`PLAN.md` §2.10): promote an existing account
//! to site admin, or create one and set its password.
//!
//! The decision logic ([`ensure_admin`]) is backend-agnostic over
//! [`AdminStore`] and [`PasswordReader`], so unit tests run on the
//! the in-process test backend with no Valkey. [`Store`](bakasync_store::valkey::Store)
//! is the production backend, built on the A01 account helpers (no second
//! user schema). Exit codes: 0 success, 1 config or store error, 2 usage
//! error.
//!
//! Moved to `bakasync-store` (SYNC-205 step 4): the [`AdminStore`] trait,
//! its outcome type, and the site-role/audit constants live in
//! [`bakasync_store::cli_admin`]; this module re-exports them so existing
//! `crate::cli::admin::*` paths keep working.

use crate::auth::accounts::StoredAccount;
use crate::auth::local::{effective_password_min, hash_password, validate_username};

pub use bakasync_store::cli_admin::{
    AUDIT_ADMIN_MAX_ENTRIES, AUDIT_APPEND_SCRIPT, AdminStore, CreateResult, SITE_ROLE_ADMIN,
};

/// Actor recorded in `audit:admin` entries: the local shell user,
/// recorded as `"cli"`.
pub const AUDIT_ACTOR_CLI: &str = "cli";
/// Audit action for a fresh account.
pub const AUDIT_ACTION_CREATE: &str = "admin.create";
/// Audit action for promoting an existing account (password untouched).
pub const AUDIT_ACTION_PROMOTE: &str = "admin.promote";

/// Password source for [`ensure_admin`]: [`TerminalTwicePrompt`] in
/// production, one stdin line for automation ([`read_password_stdin`]),
/// canned values in tests.
pub trait PasswordReader {
    /// New password, or an [`AdminError`] (usage for mismatch, store for
    /// unreadable input).
    fn read_password(&self) -> Result<String, AdminError>;
}

/// What [`ensure_admin`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdminOutcome {
    /// Existing account kept its password and is now an admin.
    Promoted,
    /// New account created as an admin.
    Created,
}

/// Failure of [`ensure_admin`]; maps to the process exit code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdminError {
    /// Bad input (username rules, password mismatch or too short): exit 2.
    Usage(String),
    /// Config, backend, or unreadable-input failure: exit 1.
    Store(String),
}

impl AdminError {
    /// Process exit code: 0 success, 1 config/store, 2 usage.
    #[must_use]
    pub fn exit_code(&self) -> i32 {
        match self {
            Self::Usage(_) => 2,
            Self::Store(_) => 1,
        }
    }

    /// One-line message for stderr; never contains the password.
    #[must_use]
    pub fn message(&self) -> &str {
        match self {
            Self::Usage(message) | Self::Store(message) => message,
        }
    }
}

/// One `audit:admin` JSON entry: actor, action, target, time (`PLAN.md` §4).
/// Built with `json!` + `Display` (like
/// [`crate::api::rest::admin_store::audit_entry`]): `Value::to_string` is
/// infallible, so auditing never panics on serialization. Field order
/// matches the historic struct layout.
#[must_use]
pub fn audit_entry(action: &str, target: &str, now_secs: u64) -> String {
    serde_json::json!({
        "actor": AUDIT_ACTOR_CLI,
        "action": action,
        "target": target,
        "time": now_secs,
    })
    .to_string()
}

/// Current Unix time in seconds, for audit entries.
#[must_use]
pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Promote `username` to admin, or create it as one.
///
/// An existing account keeps its password; only its site role changes. A
/// new username is created after the password passes the effective minimum
/// (`PASSWORD_MIN_LENGTH`, floor 8) and is hashed with argon2id. Both paths
/// append one `audit:admin` entry with actor `"cli"`.
pub async fn ensure_admin<S: AdminStore, P: PasswordReader>(
    store: &S,
    reader: &P,
    username: &str,
    password_min_length: u32,
) -> Result<AdminOutcome, AdminError> {
    if let Err(err) = validate_username(username) {
        return Err(AdminError::Usage(err.to_string()));
    }
    if let Some(found) = lookup(store, username).await? {
        store
            .set_site_role(&found.uid, SITE_ROLE_ADMIN)
            .await
            .map_err(|err| AdminError::Store(format!("role update failed: {err:?}")))?;
        append_audit(store, AUDIT_ACTION_PROMOTE, username).await?;
        return Ok(AdminOutcome::Promoted);
    }
    let password = reader.read_password()?;
    let min = effective_password_min(password_min_length);
    if (password.chars().count() as u32) < min {
        return Err(AdminError::Usage(format!(
            "password must be at least {min} characters"
        )));
    }
    let hash = hash_password(&password)
        .map_err(|err| AdminError::Store(format!("password hashing failed: {err}")))?;
    match store
        .create_admin(username, &hash)
        .await
        .map_err(|err| AdminError::Store(format!("account create failed: {err:?}")))?
    {
        CreateResult::Created { .. } => {
            append_audit(store, AUDIT_ACTION_CREATE, username).await?;
            Ok(AdminOutcome::Created)
        }
        // Lost a concurrent claim: promote the winner instead.
        CreateResult::NameTaken => {
            let found = lookup(store, username)
                .await?
                .ok_or_else(|| AdminError::Store("account vanished after claim".to_owned()))?;
            store
                .set_site_role(&found.uid, SITE_ROLE_ADMIN)
                .await
                .map_err(|err| AdminError::Store(format!("role update failed: {err:?}")))?;
            append_audit(store, AUDIT_ACTION_PROMOTE, username).await?;
            Ok(AdminOutcome::Promoted)
        }
    }
}

/// Double terminal prompt with no echo, via `rpassword`.
pub struct TerminalTwicePrompt;

impl PasswordReader for TerminalTwicePrompt {
    fn read_password(&self) -> Result<String, AdminError> {
        let first = rpassword::prompt_password("New password: ")
            .map_err(|err| AdminError::Store(format!("password prompt failed: {err}")))?;
        let second = rpassword::prompt_password("Confirm password: ")
            .map_err(|err| AdminError::Store(format!("password prompt failed: {err}")))?;
        if first != second {
            return Err(AdminError::Usage("passwords do not match".to_owned()));
        }
        Ok(first)
    }
}

/// One password line from stdin (automation; used when stdin is not a
/// terminal). The trailing newline is stripped; there is no second prompt.
pub fn read_password_stdin() -> Result<String, AdminError> {
    use std::io::BufRead as _;
    let mut line = String::new();
    std::io::BufReader::new(std::io::stdin())
        .read_line(&mut line)
        .map_err(|err| AdminError::Store(format!("stdin read failed: {err}")))?;
    let line = line.strip_suffix('\n').unwrap_or(&line);
    let line = line.strip_suffix('\r').unwrap_or(line);
    Ok(line.to_owned())
}

async fn lookup<S: AdminStore>(
    store: &S,
    username: &str,
) -> Result<Option<StoredAccount>, AdminError> {
    store
        .find_by_name(username)
        .await
        .map_err(|err| AdminError::Store(format!("account lookup failed: {err:?}")))
}

async fn append_audit<S: AdminStore>(
    store: &S,
    action: &str,
    username: &str,
) -> Result<(), AdminError> {
    let entry = audit_entry(action, username, now_secs());
    store
        .append_audit(&entry)
        .await
        .map_err(|err| AdminError::Store(format!("audit write failed: {err:?}")))
}

#[cfg(test)]
mod tests {
    use super::{AUDIT_ADMIN_MAX_ENTRIES, AdminStore};
    use crate::test_support::KevyStore;

    #[tokio::test]
    async fn audit_append_is_capped_like_the_valkey_script() {
        let store = KevyStore::default();
        for n in 0..(AUDIT_ADMIN_MAX_ENTRIES + 50) {
            AdminStore::append_audit(&store, &format!("entry-{n}"))
                .await
                .unwrap();
        }
        let entries = store.audit_entries();
        assert_eq!(entries.len(), AUDIT_ADMIN_MAX_ENTRIES);
        // The oldest 50 are dropped; the newest entry is always kept.
        assert_eq!(entries.first().unwrap(), "entry-50");
        assert_eq!(
            entries.last().unwrap(),
            &format!("entry-{}", AUDIT_ADMIN_MAX_ENTRIES + 49)
        );
    }
}
