//! Session → [`Caller`](crate::realtime::admission::Caller) mapping for the
//! WS engine (SYNC-207 step 6).
//!
//! The `room:join` path resolves the logged-in side through
//! [`session_account`]/[`session_caller`]; the anonymous
//! [`Caller::Anonymous`](crate::realtime::admission::Caller::Anonymous) half
//! (browser-kept `userId` + `userSecret`) is built by the join flow itself —
//! this module only answers "which account, if any".
//!
//! `None` means anonymous: no session uid, an unknown uid, a disabled
//! account, or a missing row. A disabled account is treated as anonymous.
//! Backed by [`bakasync_store::AccountRepo`] and `tower-sessions` only; the
//! session-cookie layer and the HTTP auth routes stay in the monolith.
//! [`presence_name`] and the argon2id account-password helpers are the same
//! semantics as the monolith `auth` copies (one pure function each, kept
//! side by side so this crate never imports the auth layer).

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, PasswordVerifier, phc::PasswordHash};
use tower_sessions::Session;

use bakasync_domain::accounts::StoredAccount;
use bakasync_store::AccountRepo;

use crate::realtime::admission::{Caller, SiteRole};

/// Session record key carrying the logged-in account uid. Mirrors the
/// monolith `auth::sessions::SESSION_USER_KEY` (`"uid"`); read directly so
/// this crate never imports the session layer.
const SESSION_USER_KEY: &str = "uid";

/// The logged-in uid carried by `session`, or `None` for anonymous sockets.
async fn session_user(session: &Session) -> Option<String> {
    session.get::<String>(SESSION_USER_KEY).await.ok().flatten()
}

/// Map the stored site-role string to [`SiteRole`]. Unknown values fall back
/// to `User`: the admin role is only ever written as `"admin"`.
#[must_use]
pub fn site_role_from_str(role: &str) -> SiteRole {
    if role == "admin" {
        SiteRole::Admin
    } else {
        SiteRole::User
    }
}

/// Build the account [`Caller`] for a live (non-disabled) account row.
/// The admin role is carried through; room rights still come from room
/// roles only.
#[must_use]
pub fn account_caller(account: &StoredAccount) -> Caller {
    Caller::Account {
        user_id: account.uid.clone(),
        site_role: site_role_from_str(&account.site_role),
    }
}

/// The session's account row, or `None` for anonymous sessions (no uid,
/// unknown uid, disabled account). Store errors propagate so callers can
/// fail closed instead of silently downgrading.
pub async fn session_account<S: AccountRepo>(
    accounts: &S,
    session: &Session,
) -> Result<Option<StoredAccount>, S::Error> {
    let Some(uid) = session_user(session).await else {
        return Ok(None);
    };
    let account = accounts.find_by_uid(&uid).await?;
    Ok(account.filter(|row| !row.disabled))
}

/// The session's account [`Caller`], or `None` for anonymous sessions
/// (see [`session_account`]).
pub async fn session_caller<S: AccountRepo>(
    accounts: &S,
    session: &Session,
) -> Result<Option<Caller>, S::Error> {
    Ok(session_account(accounts, session)
        .await?
        .as_ref()
        .map(account_caller))
}

/// Presence name for an account user: the display name when set (and
/// non-blank), else the username. Same rule as the monolith
/// `auth::accounts::presence_name` copy.
#[must_use]
pub fn presence_name<'a>(display_name: Option<&'a str>, username: &'a str) -> &'a str {
    display_name
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(username)
}

/// Hash a password with argon2id (default parameters) and a fresh random
/// salt. Same primitive and parameters as the monolith `auth::local` copy.
pub fn hash_password(password: &str) -> Result<String, argon2::password_hash::Error> {
    Argon2::default()
        .hash_password(password.as_bytes())
        .map(|hash| hash.to_string())
}

/// Check a candidate password against a stored PHC hash with the crate's
/// constant-time verify. `false` for a wrong password and for a malformed
/// hash. Same rule as the monolith `auth::local` copy.
#[must_use]
pub fn verify_password(password: &str, hash: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(hash) else {
        return false;
    };
    Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok()
}
