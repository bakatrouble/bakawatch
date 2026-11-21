//! Session-to-[`Caller`](crate::realtime::admission::Caller) conversion
//! (`PLAN.md` §2.2, §2.8, §2.10).
//!
//! Single home for the session → account-`Caller` mapping. `GET /api/me`
//! (`rest::me`), the HTTP room-creation path (T07), and the WS `room:join`
//! path (T09 follow-up) all resolve the logged-in side through
//! [`session_caller`]; nothing here changes their behavior. The anonymous
//! [`Caller::Anonymous`](crate::realtime::admission::Caller::Anonymous) half
//! (browser-kept `userId` + `userSecret`) is built by those callers
//! themselves — this module only answers "which account, if any".
//!
//! `None` means anonymous: no session uid, an unknown uid, a disabled
//! account, or a missing row. A disabled account is treated as anonymous
//! (same as A01 login, which refuses it outright).
use tower_sessions::Session;

use super::accounts::StoredAccount;
use super::sessions::session_user;
use bakasync_store::AccountRepo;
use bakasync_ws::realtime::admission::{Caller, SiteRole};

/// Map the stored site-role string to [`SiteRole`]. Unknown values fall back
/// to `User`: the admin role is only ever written as `"admin"` (§2.10).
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
/// roles only (§2.10).
#[must_use]
pub fn account_caller(account: &StoredAccount) -> Caller {
    Caller::Account {
        user_id: account.uid.clone(),
        site_role: site_role_from_str(&account.site_role),
    }
}

/// Login methods on the account: `local` when a password hash is set, plus
/// `oidc` when the identities set holds an OIDC link (`PLAN.md` §4).
/// A02 wires the OIDC half; an OIDC-only user (empty password hash) with no
/// link reports no methods yet.
#[must_use]
pub fn login_methods(account: &StoredAccount, identities: &[String]) -> Vec<String> {
    let mut methods = Vec::new();
    if !account.password_hash.is_empty() {
        methods.push("local".to_owned());
    }
    if identities
        .iter()
        .any(|member| member == super::oidc_identity::OIDC_IDENTITY_MEMBER)
    {
        methods.push("oidc".to_owned());
    }
    methods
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
