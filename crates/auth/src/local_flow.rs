//! Local (username and password) sign-in: register, login, and logout. Each
//! flow returns the account it signed in or the refusal; the api maps those
//! to responses and sets the session cookie through this module.

use tower_sessions::Session;

use bakawatch_store::accounts::{AccountRepo, RegisterOutcome, SITE_ROLE_USER};
use bakawatch_store::throttle::ThrottleStore;
use bakawatch_telemetry::redact::redact;

use crate::local::{effective_password_min, validate_username};
use crate::{local_async, sessions, throttle};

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
pub async fn register<S: AccountRepo>(
    accounts: &S,
    session: &Session,
    enabled: bool,
    password_min_length: u32,
    username: &str,
    password: &str,
) -> Result<SignedIn, RegisterRefusal> {
    if !enabled {
        return Err(RegisterRefusal::Disabled);
    }
    if let Err(error) = validate_username(username) {
        return Err(RegisterRefusal::InvalidUsername(error.to_string()));
    }
    let min = effective_password_min(password_min_length);
    if (min as usize) > password.chars().count() {
        return Err(RegisterRefusal::PasswordTooShort { min });
    }
    let hash = local_async::hash_account_password_async(password)
        .await
        .map_err(|_| RegisterRefusal::Internal)?;
    let outcome = accounts
        .create_account(username, &hash)
        .await
        .map_err(|_| RegisterRefusal::Internal)?;
    match outcome {
        RegisterOutcome::NameTaken => {
            tracing::debug!(outcome = "username_taken", user = %redact("username", username), "auth register");
            Err(RegisterRefusal::NameTaken)
        }
        RegisterOutcome::Created { uid } => {
            sessions::login_session(session, &uid)
                .await
                .map_err(|_| RegisterRefusal::Internal)?;
            tracing::info!(outcome = "created", user = %redact("username", username), "auth register");
            Ok(SignedIn {
                uid,
                username: username.to_owned(),
                site_role: SITE_ROLE_USER.to_owned(),
            })
        }
    }
}

/// Check the throttle, verify the credentials, and log the session in.
/// Every failed attempt is recorded against the client IP and the username.
///
/// # Errors
/// [`LoginRefusal`] for the refusal or failure the api maps to a status.
pub async fn login<S: AccountRepo>(
    accounts: &S,
    throttles: &bakawatch_store::store::Throttles,
    session: &Session,
    enabled: bool,
    client_ip: &str,
    username: &str,
    password: &str,
) -> Result<SignedIn, LoginRefusal> {
    if !enabled {
        return Err(LoginRefusal::Disabled);
    }
    // Throttle before any lookup (fail-closed: a store error denies).
    match throttle::check_login_throttle(throttles, client_ip, username).await {
        Err(_) => return Err(LoginRefusal::Internal),
        Ok(decision) if !decision.allowed => {
            tracing::debug!(outcome = "throttled", retry_after_secs = decision.retry_after_secs, user = %redact("username", username), "auth login");
            return Err(LoginRefusal::Throttled {
                retry_after_secs: decision.retry_after_secs,
            });
        }
        Ok(_) => {}
    }
    let account = match accounts.find_by_username(username).await {
        Err(_) => return Err(LoginRefusal::Internal),
        Ok(None) => {
            record_failure(throttles, client_ip, username).await;
            tracing::debug!(outcome = "invalid_credentials", user = %redact("username", username), "auth login");
            return Err(LoginRefusal::InvalidCredentials);
        }
        Ok(Some(account)) => account,
    };
    if account.disabled {
        record_failure(throttles, client_ip, username).await;
        tracing::debug!(outcome = "account_disabled", user = %redact("username", username), "auth login");
        return Err(LoginRefusal::AccountDisabled);
    }
    if account.password_hash.is_empty() {
        record_failure(throttles, client_ip, username).await;
        tracing::debug!(outcome = "invalid_credentials", user = %redact("username", username), "auth login");
        return Err(LoginRefusal::InvalidCredentials);
    }
    // Blocking failure: fail closed, never a denial and never a login.
    match local_async::verify_account_password_async(password, &account.password_hash).await {
        Ok(true) => {}
        Ok(false) => {
            record_failure(throttles, client_ip, username).await;
            tracing::debug!(outcome = "invalid_credentials", user = %redact("username", username), "auth login");
            return Err(LoginRefusal::InvalidCredentials);
        }
        Err(_) => return Err(LoginRefusal::Internal),
    }
    sessions::login_session(session, &account.uid)
        .await
        .map_err(|_| LoginRefusal::Internal)?;
    tracing::info!(outcome = "ok", user = %redact("username", &account.username), "auth login");
    Ok(SignedIn {
        uid: account.uid,
        username: account.username,
        site_role: account.site_role,
    })
}

/// End the session.
///
/// # Errors
/// The session store's error when the session cannot be deleted.
pub async fn logout(session: &Session) -> Result<(), tower_sessions::session::Error> {
    sessions::destroy_session(session).await?;
    tracing::info!("auth logout");
    Ok(())
}

async fn record_failure<S: ThrottleStore>(store: &S, ip: &str, username: &str) {
    let _ = throttle::record_login_failure(store, ip, username).await;
}
