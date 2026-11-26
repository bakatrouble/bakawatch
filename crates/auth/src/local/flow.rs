//! Local (username and password) sign-in: register, login, and logout. Each
//! flow returns the account it signed in or the refusal; the api maps those
//! to responses and sets the session cookie through this module.

use tower_sessions::Session;

use bakawatch_schema::account::AccountView;
use bakawatch_schema::room::SiteRole;
use bakawatch_store::Store;
use bakawatch_store::accounts::RegisterOutcome;
use bakawatch_telemetry::redact::redact;

use crate::local::{effective_password_min, hash_async, validate_username};
use crate::session::{destroy_session, login_session};
use crate::throttle;

/// The account a flow signed in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedIn {
    /// Account id.
    pub uid: String,
    /// Login name.
    pub username: String,
    /// `user` or `admin`.
    pub site_role: String,
}

/// Why a register was refused or failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RegisterRefusal {
    /// Local accounts are switched off.
    Disabled,
    /// The username is not acceptable (the message says why).
    InvalidUsername(String),
    /// The password is shorter than the configured minimum.
    PasswordTooShort {
        /// Minimum length in characters.
        min: u32,
    },
    /// The username is taken.
    NameTaken,
    /// A hashing, store, or session failure.
    Internal,
}

/// Why a login was refused or failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoginRefusal {
    /// Local accounts are switched off.
    Disabled,
    /// Too many failures; try again after this many seconds.
    Throttled {
        /// Seconds until the next attempt is allowed.
        retry_after_secs: u64,
    },
    /// Unknown user, wrong password, or no password set (indistinguishable).
    InvalidCredentials,
    /// The account exists but is disabled.
    AccountDisabled,
    /// A store, hashing, or session failure (fail closed).
    Internal,
}

/// Register a local account and log it in.
///
/// # Errors
/// [`RegisterRefusal`] for the refusal or failure the api maps to a status.
pub async fn register(
    store: &Store,
    session: &Session,
    enabled: bool,
    password_min_length: u32,
    username: &str,
    password: &str,
) -> Result<SignedIn, RegisterRefusal> {
    if !enabled {
        return Err(RegisterRefusal::Disabled);
    }
    check_registration(username, password, password_min_length)?;
    let hash = hash_async::hash_account_password_async(password)
        .await
        .map_err(|_| RegisterRefusal::Internal)?;
    create_and_login(store, session, username, &hash).await
}

/// Refuse a username or password the policy rejects, before any store work.
fn check_registration(
    username: &str,
    password: &str,
    password_min_length: u32,
) -> Result<(), RegisterRefusal> {
    if let Err(error) = validate_username(username) {
        return Err(RegisterRefusal::InvalidUsername(error.to_string()));
    }
    let min = effective_password_min(password_min_length);
    if (min as usize) > password.chars().count() {
        return Err(RegisterRefusal::PasswordTooShort { min });
    }
    Ok(())
}

async fn create_and_login(
    store: &Store,
    session: &Session,
    username: &str,
    hash: &str,
) -> Result<SignedIn, RegisterRefusal> {
    let uid = create_account_row(store, username, hash).await?;
    login_session(session, &uid)
        .await
        .map_err(|_| RegisterRefusal::Internal)?;
    tracing::info!(outcome = "created", user = %redact("username", username), "auth register");
    Ok(SignedIn {
        uid,
        username: username.to_owned(),
        site_role: SiteRole::User.as_str().to_owned(),
    })
}

async fn create_account_row(
    store: &Store,
    username: &str,
    hash: &str,
) -> Result<String, RegisterRefusal> {
    let outcome = store
        .accounts
        .create_account(username, hash)
        .await
        .map_err(|_| RegisterRefusal::Internal)?;
    match outcome {
        RegisterOutcome::Created { uid } => Ok(uid),
        RegisterOutcome::NameTaken => {
            tracing::debug!(outcome = "username_taken", user = %redact("username", username), "auth register");
            Err(RegisterRefusal::NameTaken)
        }
    }
}

/// Check the throttle, verify the credentials, and log the session in.
/// Every failed attempt is recorded against the client IP and the username.
///
/// # Errors
/// [`LoginRefusal`] for the refusal or failure the api maps to a status.
pub async fn login(
    store: &Store,
    session: &Session,
    enabled: bool,
    client_ip: &str,
    username: &str,
    password: &str,
) -> Result<SignedIn, LoginRefusal> {
    if !enabled {
        return Err(LoginRefusal::Disabled);
    }
    check_throttle(store, client_ip, username).await?;
    let account = authenticate(store, client_ip, username, password).await?;
    login_session(session, &account.uid)
        .await
        .map_err(|_| LoginRefusal::Internal)?;
    tracing::info!(outcome = "ok", user = %redact("username", &account.username), "auth login");
    Ok(SignedIn {
        uid: account.uid,
        username: account.username,
        site_role: account.site_role,
    })
}

/// Throttle before any lookup (fail-closed: a store error denies).
async fn check_throttle(
    store: &Store,
    client_ip: &str,
    username: &str,
) -> Result<(), LoginRefusal> {
    match throttle::check_login_throttle(store, client_ip, username).await {
        Err(_) => Err(LoginRefusal::Internal),
        Ok(decision) if !decision.allowed => {
            tracing::debug!(outcome = "throttled", retry_after_secs = decision.retry_after_secs, user = %redact("username", username), "auth login");
            Err(LoginRefusal::Throttled {
                retry_after_secs: decision.retry_after_secs,
            })
        }
        Ok(_) => Ok(()),
    }
}

/// Look the account up and verify its password, recording every failed
/// attempt against the client IP and the username.
async fn authenticate(
    store: &Store,
    client_ip: &str,
    username: &str,
    password: &str,
) -> Result<AccountView, LoginRefusal> {
    let check = CredentialCheck {
        store,
        client_ip,
        username,
    };
    let account = match store.accounts.find_by_username(username).await {
        Err(_) => return Err(LoginRefusal::Internal),
        Ok(None) => return Err(check.reject_invalid().await),
        Ok(Some(account)) => account,
    };
    if account.disabled {
        record_failure(store, client_ip, username).await;
        tracing::debug!(outcome = "account_disabled", user = %redact("username", username), "auth login");
        return Err(LoginRefusal::AccountDisabled);
    }
    if !account.has_password {
        return Err(check.reject_invalid().await);
    }
    check.verify(&account, password).await?;
    Ok(account)
}

/// One password attempt: records a failure and answers with the refusal the
/// caller must return.
struct CredentialCheck<'a> {
    store: &'a Store,
    client_ip: &'a str,
    username: &'a str,
}

impl CredentialCheck<'_> {
    async fn reject_invalid(&self) -> LoginRefusal {
        record_failure(self.store, self.client_ip, self.username).await;
        tracing::debug!(outcome = "invalid_credentials", user = %redact("username", self.username), "auth login");
        LoginRefusal::InvalidCredentials
    }

    /// Blocking failure: fail closed, never a denial and never a login.
    async fn verify(&self, account: &AccountView, password: &str) -> Result<(), LoginRefusal> {
        let hash = match self.store.accounts.password_hash(&account.uid).await {
            Err(_) | Ok(None) => return Err(self.reject_invalid().await),
            Ok(Some(hash)) => hash,
        };
        match hash_async::verify_account_password_async(password, &hash).await {
            Ok(true) => Ok(()),
            Ok(false) => Err(self.reject_invalid().await),
            Err(_) => Err(LoginRefusal::Internal),
        }
    }
}

/// End the session.
///
/// # Errors
/// The session store's error when the session cannot be deleted.
pub async fn logout(session: &Session) -> Result<(), tower_sessions::session::Error> {
    destroy_session(session).await?;
    tracing::info!("auth logout");
    Ok(())
}

async fn record_failure(store: &Store, ip: &str, username: &str) {
    let _ = throttle::record_login_failure(store, ip, username).await;
}
