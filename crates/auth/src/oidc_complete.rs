//! Completing an OpenID Connect sign-in or account link. The callback checks
//! the state and the code through the provider, then links the identity to
//! the session's account or finds or creates the account and logs it in. The
//! api maps the outcomes to HTTP.

use openidconnect::core::CoreResponseType;
use openidconnect::{AuthenticationFlow, CsrfToken, Nonce, PkceCodeChallenge};
use tower_sessions::Session;

use bakasync_domain::accounts::AccountRepo;
use bakasync_domain::identities::{
    FindOrCreateError, FindOrCreateOutcome, LinkOutcome, OIDC_IDENTITY_MEMBER, OIDC_PROVIDER,
    OidcLinkStore, OidcStore, UnlinkOutcome, find_or_create_account,
};
use bakasync_store::IdentityRepo;

use crate::oidc_flow::{OidcConfig, PendingLogin, save_pending, take_pending};
use crate::oidc_link::take_link_for;
use crate::oidc_provider::{
    NoProxyAdapter, OidcFailure, discover_client, exchange_code_for_claims,
};
use crate::sessions::{login_session, session_user};
use crate::{caller, oidc_link};

use crate::local_flow::SignedIn;

/// The callback query, as the provider sent it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CallbackInput {
    /// The provider's `error` parameter, when it refused the login.
    pub provider_error: bool,
    /// The authorization code.
    pub code: Option<String>,
    /// The `state` echoed back.
    pub state: Option<String>,
}

/// A completed callback.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CallbackSuccess {
    /// A plain login: the session is now this account.
    SignedIn(SignedIn),
    /// A link: the identity is attached to the session's account.
    Linked(SignedIn),
}

/// Why a callback was refused or failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CallbackError {
    /// The provider refused the login.
    ProviderRefused,
    /// No code or no state in the query.
    MissingParams,
    /// No pending login in the session (or already consumed).
    NoPendingLogin,
    /// The echoed state is not the one that was sent.
    StateMismatch,
    /// Discovery, the client, or the code exchange failed; `fallback` is the
    /// message the caller shows.
    Provider {
        /// The failure from the provider step.
        failure: OidcFailure,
        /// The public message for this step.
        fallback: &'static str,
    },
    /// The account or identity store failed.
    Store,
    /// No free username could be allocated for a new account.
    UsernameExhausted,
    /// The account is disabled.
    AccountDisabled,
    /// The session changed during the link flow; start again.
    SessionChanged,
    /// The link target account no longer exists.
    UnknownAccount,
    /// The identity is linked to a different account.
    IdentityConflict,
    /// The session could not be written.
    Session,
}

/// Why an unlink was refused or failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UnlinkError {
    /// Not a known identity provider.
    UnknownProvider,
    /// No logged-in account.
    Unauthenticated,
    /// No identity is linked for this provider.
    NotLinked,
    /// Unlinking would leave the account without a login method.
    LastLoginMethod,
    /// A store or session failure.
    Store,
}

/// Complete the callback for `query`, using the session's pending login.
///
/// # Errors
/// [`CallbackError`] for the refusal or failure the api maps to a status.
pub async fn complete_callback<S>(
    config: &OidcConfig,
    accounts: &S,
    session: &Session,
    query: CallbackInput,
) -> Result<CallbackSuccess, CallbackError>
where
    S: OidcStore + OidcLinkStore + AccountRepo + IdentityRepo,
{
    if query.provider_error {
        return Err(CallbackError::ProviderRefused);
    }
    let (Some(code), Some(received_state)) = (query.code, query.state) else {
        return Err(CallbackError::MissingParams);
    };
    // Consumed before the pending login: a failed callback must clear the
    // marker so a later plain login is never treated as a link.
    let link_for_uid = take_link_for(session).await;
    // One-time use: consumed even when the state check below fails.
    let Some(pending) = take_pending(session).await else {
        return Err(CallbackError::NoPendingLogin);
    };
    if pending.state != received_state {
        return Err(CallbackError::StateMismatch);
    }
    let adapter = NoProxyAdapter::new().map_err(|error| CallbackError::Provider {
        failure: OidcFailure::Client(format!("oidc http client failed: {error}")),
        fallback: "identity provider unavailable",
    })?;
    let client =
        discover_client(config, &adapter)
            .await
            .map_err(|failure| CallbackError::Provider {
                failure,
                fallback: "identity provider unavailable",
            })?;
    let (sub, preferred) = exchange_code_for_claims(
        &client,
        &adapter,
        code,
        pending.pkce_verifier.clone(),
        &pending.nonce,
    )
    .await
    .map_err(|failure| CallbackError::Provider {
        failure,
        fallback: "code exchange failed",
    })?;
    if let Some(link_uid) = link_for_uid {
        return link_identity(accounts, session, &link_uid, &sub)
            .await
            .map(CallbackSuccess::Linked);
    }
    let outcome = find_or_create_account(accounts, preferred.as_deref(), &sub)
        .await
        .map_err(|error| match error {
            FindOrCreateError::Store(_) | FindOrCreateError::RowMissing => CallbackError::Store,
            FindOrCreateError::UsernameExhausted => CallbackError::UsernameExhausted,
        })?;
    let account = match &outcome {
        FindOrCreateOutcome::Found { account } | FindOrCreateOutcome::Created { account } => {
            account
        }
    };
    if account.disabled {
        return Err(CallbackError::AccountDisabled);
    }
    login_session(session, &account.uid)
        .await
        .map_err(|_| CallbackError::Session)?;
    Ok(CallbackSuccess::SignedIn(SignedIn {
        uid: account.uid.clone(),
        username: account.username.clone(),
        site_role: account.site_role.clone(),
    }))
}

/// The link branch: attach `sub` to `link_uid` when the session still belongs
/// to that account.
async fn link_identity<S>(
    accounts: &S,
    session: &Session,
    link_uid: &str,
    sub: &str,
) -> Result<SignedIn, CallbackError>
where
    S: AccountRepo + IdentityRepo,
{
    // A mid-flow logout must not attach the identity to a stale uid.
    if session_user(session).await.as_deref() != Some(link_uid) {
        return Err(CallbackError::SessionChanged);
    }
    let account = match accounts.find_by_uid(link_uid).await {
        Err(_) => return Err(CallbackError::Store),
        Ok(None) => return Err(CallbackError::UnknownAccount),
        Ok(Some(row)) => row,
    };
    if account.disabled {
        return Err(CallbackError::AccountDisabled);
    }
    match IdentityRepo::link_identity(accounts, OIDC_PROVIDER, sub, link_uid).await {
        Err(_) => Err(CallbackError::Store),
        Ok(LinkOutcome::Conflict) => Err(CallbackError::IdentityConflict),
        Ok(LinkOutcome::Linked | LinkOutcome::AlreadyLinked) => Ok(SignedIn {
            uid: account.uid,
            username: account.username,
            site_role: account.site_role,
        }),
    }
}

/// Start an account link for the signed-in session: remember which account
/// the next callback attaches to.
///
/// # Errors
/// [`CallbackError::Store`] when the account lookup or the session write fails;
/// [`CallbackError::UnknownAccount`] when no account is signed in.
pub async fn begin_link<A: AccountRepo>(
    accounts: &A,
    session: &Session,
) -> Result<(), CallbackError> {
    let account = match caller::session_account(accounts, session).await {
        Err(_) => return Err(CallbackError::Store),
        Ok(None) => return Err(CallbackError::UnknownAccount),
        Ok(Some(row)) => row,
    };
    oidc_link::save_link_for(session, &account.uid)
        .await
        .map_err(|_| CallbackError::Session)
}

/// Remember the pending login for the next callback (state, nonce, PKCE).
///
/// # Errors
/// The session store's error when the pending login cannot be saved.
pub async fn remember_pending(
    session: &Session,
    pending: &crate::oidc_flow::PendingLogin,
) -> Result<(), tower_sessions::session::Error> {
    save_pending(session, pending).await
}

/// Unlink the OIDC identity from the signed-in account. Refused when it is the
/// last login method.
///
/// # Errors
/// [`UnlinkError`] for the refusal or failure the api maps to a status.
pub async fn unlink<A>(accounts: &A, session: &Session, provider: &str) -> Result<(), UnlinkError>
where
    A: AccountRepo + IdentityRepo,
{
    if provider != OIDC_PROVIDER {
        return Err(UnlinkError::UnknownProvider);
    }
    let account = match caller::session_account(accounts, session).await {
        Err(_) => return Err(UnlinkError::Store),
        Ok(None) => return Err(UnlinkError::Unauthenticated),
        Ok(Some(row)) => row,
    };
    let identities = IdentityRepo::list_identities(accounts, &account.uid)
        .await
        .map_err(|_| UnlinkError::Store)?;
    if !identities
        .iter()
        .any(|member| member == OIDC_IDENTITY_MEMBER)
    {
        return Err(UnlinkError::NotLinked);
    }
    let other_method_remains =
        !account.password_hash.is_empty() || identities.iter().any(|m| m != OIDC_IDENTITY_MEMBER);
    if !other_method_remains {
        return Err(UnlinkError::LastLoginMethod);
    }
    match IdentityRepo::unlink_identity(accounts, provider, &account.uid).await {
        Err(_) => Err(UnlinkError::Store),
        Ok(UnlinkOutcome::NoLink) => Err(UnlinkError::NotLinked),
        Ok(UnlinkOutcome::Removed) => Ok(()),
    }
}

/// Why starting a login failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BeginError {
    /// Discovery or the HTTP client failed; `fallback` is the public message.
    Provider {
        /// The failure from the provider step.
        failure: OidcFailure,
        /// The public message for this step.
        fallback: &'static str,
    },
    /// The pending login could not be saved to the session.
    Session,
}

/// Start a login: discover the provider, remember the state, nonce, and PKCE
/// verifier in the session, and return the authorization URL to redirect to.
///
/// # Errors
/// [`BeginError`] when discovery or the session write fails.
pub async fn begin_login(config: &OidcConfig, session: &Session) -> Result<String, BeginError> {
    let adapter = NoProxyAdapter::new().map_err(|error| BeginError::Provider {
        failure: OidcFailure::Client(format!("oidc http client failed: {error}")),
        fallback: "identity provider unavailable",
    })?;
    let client =
        discover_client(config, &adapter)
            .await
            .map_err(|failure| BeginError::Provider {
                failure,
                fallback: "identity provider unavailable",
            })?;
    let (pkce_challenge, pkce_verifier) = PkceCodeChallenge::new_random_sha256();
    let (auth_url, csrf, nonce) = client
        .authorize_url(
            AuthenticationFlow::<CoreResponseType>::AuthorizationCode,
            CsrfToken::new_random,
            Nonce::new_random,
        )
        .set_pkce_challenge(pkce_challenge)
        .url();
    let pending = PendingLogin {
        state: csrf.secret().clone(),
        nonce: nonce.secret().clone(),
        pkce_verifier: pkce_verifier.secret().clone(),
    };
    save_pending(session, &pending)
        .await
        .map_err(|_| BeginError::Session)?;
    Ok(auth_url.to_string())
}
