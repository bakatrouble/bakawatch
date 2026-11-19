//! Session-to-[`Caller`](crate::realtime::admission::Caller) conversion
//! (`PLAN.md` §2.2, §2.8, §2.10).
//!
//! Single home for the session → account-`Caller` mapping. `GET /api/me`
//! (`routes::me`), the HTTP room-creation path (T07), and the WS `room:join`
//! path (T09 follow-up) all resolve the logged-in side through
//! [`session_caller`]; nothing here changes their behavior. The anonymous
//! [`Caller::Anonymous`](crate::realtime::admission::Caller::Anonymous) half
//! (browser-kept `userId` + `userSecret`) is built by those callers
//! themselves — this module only answers "which account, if any".
//!
//! `None` means anonymous: no session uid, an unknown uid, a disabled
//! account, or a missing row. A disabled account is treated as anonymous
//! (same as A01 login, which refuses it outright).

#[cfg(test)]
#[allow(dead_code)]
#[allow(clippy::duplicate_mod)]
#[path = "../../tests/support/kevy_store.rs"]
mod kevy_store;
use tower_sessions::Session;

use super::accounts::StoredAccount;
use super::sessions::session_user;
use crate::realtime::admission::{Caller, SiteRole};
use crate::storage::AccountRepo;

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

#[cfg(test)]
mod tests {
    use tower_sessions::MemoryStore;

    use super::*;
    use crate::auth::accounts::{AccountStore, RegisterOutcome, register_account};
    use crate::routes::admin_store::AdminBackend;

    use crate::auth::sessions::{login_session, test_session};

    async fn stored(store: &KevyStore, username: &str, hash: &str) -> StoredAccount {
        let outcome = register_account(store, username, hash).await.unwrap();
        let uid = match outcome {
            RegisterOutcome::Created { uid } => uid,
            RegisterOutcome::NameTaken => panic!("fresh name taken"),
        };
        store.load_account(&uid).await.unwrap().unwrap()
    }

    use super::kevy_store::KevyStore;
    #[tokio::test]
    async fn no_session_uid_means_anonymous() {
        let store = KevyStore::default();
        let session = test_session(MemoryStore::default());
        assert_eq!(session_account(&store, &session).await.unwrap(), None);
        assert_eq!(session_caller(&store, &session).await.unwrap(), None);
    }

    #[tokio::test]
    async fn account_maps_to_caller_with_user_role() {
        let store = KevyStore::default();
        let row = stored(&store, "Alice", "hash").await;
        let session = test_session(MemoryStore::default());
        login_session(&session, &row.uid).await.unwrap();

        let caller = session_caller(&store, &session).await.unwrap().unwrap();
        assert_eq!(
            caller,
            Caller::Account {
                user_id: row.uid.clone(),
                site_role: SiteRole::User,
            }
        );
        assert_eq!(caller.user_id(), row.uid.as_str());
    }

    #[tokio::test]
    async fn admin_role_carried_through() {
        let store = KevyStore::default();
        let row = stored(&store, "Root", "hash").await;
        AdminBackend::set_site_role(&store, &row.uid, "admin")
            .await
            .unwrap();
        let session = test_session(MemoryStore::default());
        login_session(&session, &row.uid).await.unwrap();

        let caller = session_caller(&store, &session).await.unwrap().unwrap();
        assert_eq!(
            caller,
            Caller::Account {
                user_id: row.uid.clone(),
                site_role: SiteRole::Admin,
            }
        );
        // Unknown role strings never escalate.
        assert_eq!(site_role_from_str("superuser"), SiteRole::User);
    }

    #[tokio::test]
    async fn disabled_account_resolves_to_anonymous() {
        let store = KevyStore::default();
        let row = stored(&store, "Dave", "hash").await;
        AdminBackend::set_disabled(&store, &row.uid, true)
            .await
            .unwrap();
        let session = test_session(MemoryStore::default());
        login_session(&session, &row.uid).await.unwrap();

        assert_eq!(session_account(&store, &session).await.unwrap(), None);
        assert_eq!(session_caller(&store, &session).await.unwrap(), None);
    }

    #[tokio::test]
    async fn unknown_uid_resolves_to_anonymous() {
        let store = KevyStore::default();
        let session = test_session(MemoryStore::default());
        login_session(&session, "no-such-uid").await.unwrap();
        assert_eq!(session_caller(&store, &session).await.unwrap(), None);
    }

    #[test]
    fn login_methods_cover_local_and_oidc() {
        let mut local_only = StoredAccount {
            uid: "u1".to_owned(),
            username: "Alice".to_owned(),
            display_name: None,
            password_hash: "argon2id-hash".to_owned(),
            site_role: "user".to_owned(),
            disabled: false,
            created_at: "0".to_owned(),
        };
        assert_eq!(login_methods(&local_only, &[]), ["local"]);
        let oidc_only = StoredAccount {
            password_hash: String::new(),
            ..local_only.clone()
        };
        assert!(login_methods(&oidc_only, &[]).is_empty());
        assert_eq!(login_methods(&oidc_only, &["oidc".to_owned()]), ["oidc"]);
        local_only.password_hash = "argon2id-hash".to_owned();
        assert_eq!(
            login_methods(&local_only, &["oidc".to_owned(), "local".to_owned()]),
            ["local", "oidc"]
        );
        // Unknown members are ignored, never escalate.
        assert_eq!(
            login_methods(&oidc_only, &["superuser".to_owned()]),
            Vec::<String>::new()
        );
    }
}
