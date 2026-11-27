//! Signed-in account operations: change the password (revoking every other
//! session) and delete the account (refused while it owns rooms). The api
//! maps the outcomes to HTTP.

use tower_sessions::{Session, SessionStore, session::Id};

use bakawatch_schema::account::{AccountView, LoginMethod};
use bakawatch_schema::room::caller::SiteRole;
use bakawatch_store::Store;
use bakawatch_telemetry::redact::redact;

pub mod display;
use self::display::{AccountDisplayNameError, validate_account_display_name};

use crate::caller::{login_methods, session_account};
use crate::local::effective_password_min;
use crate::local::hash_async::{hash_account_password_async, verify_account_password_async};

/// Why a password change was refused or failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChangeError {
    /// No logged-in account.
    Unauthenticated,
    /// The account has a password and none was sent as the current one.
    CurrentPasswordRequired,
    /// The current password does not match.
    InvalidCurrentPassword,
    /// The new password is shorter than the configured minimum.
    PasswordTooShort {
        /// Minimum length in characters.
        min: u32,
    },
    /// A hashing, store, or session failure (fail closed).
    Internal,
}

/// Why an account deletion was refused or failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeleteError {
    /// No logged-in account.
    Unauthenticated,
    /// The account has a password and none was sent as the current one.
    CurrentPasswordRequired,
    /// The current password does not match.
    InvalidCurrentPassword,
    /// An account without a password must type its username to confirm.
    ConfirmationMismatch,
    /// The account owns these rooms; delete or transfer them first.
    OwnedRooms(Vec<String>),
    /// A store or session failure.
    Internal,
}

/// Change the signed-in account's password and revoke its other sessions.
///
/// # Errors
/// [`ChangeError`] for the refusal or failure the api maps to a status.
pub async fn change_password<T>(
    store: &Store,
    sessions: &T,
    session: &Session,
    current_password: Option<&str>,
    new_password: &str,
    password_min_length: u32,
) -> Result<(), ChangeError>
where
    T: SessionStore,
{
    let account = match session_account(store, session).await {
        Err(_) => return Err(ChangeError::Internal),
        Ok(None) => return Err(ChangeError::Unauthenticated),
        Ok(Some(row)) => row,
    };
    verify_current_password(store, &account, current_password).await?;
    let min = effective_password_min(password_min_length);
    if (min as usize) > new_password.chars().count() {
        return Err(ChangeError::PasswordTooShort { min });
    }
    let hash = hash_account_password_async(new_password)
        .await
        .map_err(|_| ChangeError::Internal)?;
    store
        .accounts
        .set_password_hash(&account.uid, &hash)
        .await
        .map_err(|_| ChangeError::Internal)?;
    // The current session id must be known: revoking without it could delete
    // the caller's own session.
    let Some(current_id) = session.id() else {
        return Err(ChangeError::Internal);
    };
    let keep = current_id.to_string();
    revoke_other_sessions(store, sessions, &account.uid, &keep).await?;
    // Backfill: the current session may predate the index.
    store
        .accounts
        .track_session(&account.uid, &keep)
        .await
        .map_err(|_| ChangeError::Internal)?;
    tracing::info!(outcome = "changed", user = %redact("userId", &account.uid), "password change");
    Ok(())
}

/// Check the current password when the account has one; a passwordless
/// account needs none.
async fn verify_current_password(
    store: &Store,
    account: &AccountView,
    current_password: Option<&str>,
) -> Result<(), ChangeError> {
    if !account.has_password {
        return Ok(());
    }
    let Some(current) = current_password else {
        return Err(ChangeError::CurrentPasswordRequired);
    };
    let hash = store
        .accounts
        .password_hash(&account.uid)
        .await
        .map_err(|_| ChangeError::Internal)?
        .ok_or(ChangeError::Internal)?;
    match verify_account_password_async(current, &hash).await {
        Ok(true) => Ok(()),
        Ok(false) => {
            tracing::debug!(outcome = "invalid_current_password", user = %redact("username", &account.username), "password change");
            Err(ChangeError::InvalidCurrentPassword)
        }
        Err(_) => Err(ChangeError::Internal),
    }
}

/// Delete every session of `uid` except `keep`, then drop it from the index.
async fn revoke_other_sessions<T>(
    store: &Store,
    sessions: &T,
    uid: &str,
    keep: &str,
) -> Result<(), ChangeError>
where
    T: SessionStore,
{
    let live = store
        .accounts
        .live_session_ids(uid)
        .await
        .map_err(|_| ChangeError::Internal)?;
    for sid in live {
        if sid == keep {
            continue;
        }
        // Unparseable members are index litter: drop them from the set even
        // though no record can be deleted for them.
        if let Ok(id) = sid.parse::<Id>()
            && sessions.delete(&id).await.is_err()
        {
            return Err(ChangeError::Internal);
        }
        store
            .accounts
            .forget_session(uid, &sid)
            .await
            .map_err(|_| ChangeError::Internal)?;
    }
    Ok(())
}

/// Delete the signed-in account, its sessions, and its data. Refused while
/// the account owns rooms.
///
/// # Errors
/// [`DeleteError`] for the refusal or failure the api maps to a status.
pub async fn delete_account<T>(
    store: &Store,
    sessions: &T,
    session: &Session,
    current_password: Option<&str>,
    typed_username: Option<&str>,
) -> Result<(), DeleteError>
where
    T: SessionStore,
{
    let account = match session_account(store, session).await {
        Err(_) => return Err(DeleteError::Internal),
        Ok(None) => return Err(DeleteError::Unauthenticated),
        Ok(Some(row)) => row,
    };
    let owned = store
        .rooms
        .list_owned_rooms(&account.uid)
        .await
        .map_err(|_| DeleteError::Internal)?;
    if !owned.is_empty() {
        let mut rooms: Vec<String> = owned.into_iter().map(|r| r.room_id).collect();
        rooms.sort();
        return Err(DeleteError::OwnedRooms(rooms));
    }
    authorize_delete(store, &account, current_password, typed_username).await?;
    delete_sessions(store, sessions, &account.uid).await?;
    match store.accounts.delete_account(&account.uid).await {
        Err(_) | Ok(false) => return Err(DeleteError::Internal),
        Ok(true) => {}
    }
    let _ = session.delete().await;
    tracing::info!(outcome = "deleted", user = %redact("userId", &account.uid), "account delete");
    Ok(())
}

/// Accept the deletion only with the current password, or — for an account
/// without one — the typed username.
async fn authorize_delete(
    store: &Store,
    account: &AccountView,
    current_password: Option<&str>,
    typed_username: Option<&str>,
) -> Result<(), DeleteError> {
    if !account.has_password {
        let typed = typed_username.unwrap_or("").trim().to_lowercase();
        if typed != account.username.to_lowercase() {
            return Err(DeleteError::ConfirmationMismatch);
        }
        return Ok(());
    }
    let Some(current) = current_password else {
        return Err(DeleteError::CurrentPasswordRequired);
    };
    let hash = store
        .accounts
        .password_hash(&account.uid)
        .await
        .map_err(|_| DeleteError::Internal)?
        .ok_or(DeleteError::Internal)?;
    match verify_account_password_async(current, &hash).await {
        Ok(true) => Ok(()),
        Ok(false) => Err(DeleteError::InvalidCurrentPassword),
        Err(_) => Err(DeleteError::Internal),
    }
}

/// Delete the account's session records and drop them from its index.
async fn delete_sessions<T>(store: &Store, sessions: &T, uid: &str) -> Result<(), DeleteError>
where
    T: SessionStore,
{
    let live = store
        .accounts
        .live_session_ids(uid)
        .await
        .map_err(|_| DeleteError::Internal)?;
    for sid in &live {
        if let Ok(id) = sid.parse::<Id>()
            && sessions.delete(&id).await.is_err()
        {
            return Err(DeleteError::Internal);
        }
        store
            .accounts
            .forget_session(uid, sid)
            .await
            .map_err(|_| DeleteError::Internal)?;
    }
    Ok(())
}

/// Why a display-name change was refused or failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayNameError {
    /// No logged-in account.
    Unauthenticated,
    /// Longer than the limit.
    TooLong,
    /// Contains control characters.
    InvalidCharacters,
    /// A store or session failure.
    Internal,
}

/// Set the signed-in account's display name (`None` or blank clears it).
///
/// # Errors
/// [`DisplayNameError`] for the refusal or failure the api maps to a status.
pub async fn set_display_name(
    store: &Store,
    session: &Session,
    display_name: Option<&str>,
) -> Result<Option<String>, DisplayNameError> {
    let account = match session_account(store, session).await {
        Err(_) => return Err(DisplayNameError::Internal),
        Ok(None) => return Err(DisplayNameError::Unauthenticated),
        Ok(Some(row)) => row,
    };
    let stored = validate_account_display_name(display_name).map_err(|error| match error {
        AccountDisplayNameError::TooLong => DisplayNameError::TooLong,
        AccountDisplayNameError::InvalidCharacters => DisplayNameError::InvalidCharacters,
    })?;
    store
        .accounts
        .set_display_name(&account.uid, stored.as_deref())
        .await
        .map_err(|_| DisplayNameError::Internal)?;
    tracing::info!(outcome = "changed", user = %redact("userId", &account.uid), "display name change");
    Ok(stored)
}

/// The signed-in account as the client sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MeView {
    /// The account, or `None` for an anonymous session.
    pub user: Option<MeUserView>,
    /// Login methods: `local`, `oidc`, or both.
    pub login_methods: Vec<LoginMethod>,
    /// Whether this session may create rooms.
    pub can_create_rooms: bool,
    /// Whether this session may choose a slug.
    pub can_choose_slug: bool,
}

/// The account part of [`MeView`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MeUserView {
    /// Account id.
    pub id: String,
    /// Login name.
    pub username: String,
    /// Display name, when set.
    pub display_name: Option<String>,
    /// `user` or `admin`.
    pub site_role: SiteRole,
}

/// The account backend failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AccountBackendError;

impl std::fmt::Display for AccountBackendError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("account backend unavailable")
    }
}

impl std::error::Error for AccountBackendError {}

/// The client view of the session. `allow_anonymous` is the server's policy
/// for anonymous room creation.
///
/// # Errors
/// [`AccountBackendError`] when the account backend fails.
pub async fn me_view(
    store: &Store,
    session: &Session,
    allow_anonymous: bool,
) -> Result<MeView, AccountBackendError> {
    let account = session_account(store, session)
        .await
        .map_err(|_| AccountBackendError)?;
    Ok(match account {
        Some(row) => {
            let identities = store
                .identities
                .load_identities(&row.uid)
                .await
                .map_err(|_| AccountBackendError)?;
            MeView {
                login_methods: login_methods(&row, &identities),
                user: Some(MeUserView {
                    id: row.uid,
                    username: row.username,
                    display_name: row.display_name,
                    site_role: row.site_role,
                }),
                can_create_rooms: true,
                can_choose_slug: true,
            }
        }
        None => MeView {
            user: None,
            login_methods: Vec::new(),
            can_create_rooms: allow_anonymous,
            can_choose_slug: false,
        },
    })
}
