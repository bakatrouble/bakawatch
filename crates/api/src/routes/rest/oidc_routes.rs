//! OIDC login endpoints: `GET /api/auth/oidc/login` and
//! `GET /api/auth/oidc/callback`.
//!
//! The login handler runs discovery from `OIDC_ISSUER`, builds an authorize
//! URL (PKCE S256, fresh `state` + `nonce`), stores the pending secrets in
//! the session ([`PendingLogin`](bakasync_auth::oidc_flow::PendingLogin)), and
//! redirects (302) to the IdP. The callback handler validates `state`,
//! exchanges the code and verifies the ID token
//! ([`exchange_code_for_claims`](bakasync_auth::oidc_provider::exchange_code_for_claims)),
//! then finds the account by `user:identity:{provider}:{sub}` or creates one
//! ([`find_or_create_account`](bakasync_auth::oidc_flow::find_or_create_account))
//! and creates the session — the same `bakasync_session` cookie as local
//! login ([`login_session`](bakasync_auth::sessions::login_session)).
//!
//! When OIDC is disabled both routes answer 404.

use axum::{
    Json, Router,
    extract::{Query, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use openidconnect::{
    AuthenticationFlow, CsrfToken, Nonce, PkceCodeChallenge, core::CoreResponseType,
};
use tower_sessions::Session;

use super::oidc_link;
use crate::routes::rest::http_problem::problem_response;
use crate::routes::rest::schema::auth::AuthUser;
use crate::routes::rest::schema::oidc_routes::CallbackQuery;
use bakasync_auth::oidc_flow::{OidcConfig, PendingLogin, save_pending, take_pending};
use bakasync_auth::oidc_link::take_link_for;
use bakasync_auth::oidc_provider::{
    NoProxyAdapter, OidcFailure, discover_client, exchange_code_for_claims,
};
use bakasync_auth::sessions::login_session;
use bakasync_config::ServeConfig;
use bakasync_domain::identities::OidcLinkStore;
use bakasync_domain::identities::OidcStore;
use bakasync_domain::identities::{FindOrCreateError, FindOrCreateOutcome, find_or_create_account};
use bakasync_store::valkey::Store;
use bakasync_store::{AccountRepo, IdentityRepo};

/// Build the OIDC config from the already-parsed serve config.
///
/// Replaces the old `From<&ServeConfig>` impl: after the move both types are
/// foreign to `bakasync-api`, so the orphan rule forbids the impl. Same seam
/// pattern as `ws_config_from_serve`.
#[must_use]
pub fn oidc_config_from_serve(cfg: &ServeConfig) -> OidcConfig {
    let enabled = cfg.oidc_enabled();
    OidcConfig {
        issuer: cfg.oidc_issuer.clone().unwrap_or_default(),
        client_id: cfg.oidc_client_id.clone().unwrap_or_default(),
        client_secret: cfg.oidc_client_secret.clone().unwrap_or_default(),
        redirect_url: cfg.oidc_redirect_url.clone().unwrap_or_default(),
        enabled,
    }
}

/// HTTP status for an [`OidcFailure`]: misconfiguration and client build
/// failures are 500s, transport/exchange gaps are 502s, bad tokens are
/// 401s. Lives here (not in `bakasync-auth`) because it maps to axum
/// statuses.
fn failure_status(failure: &OidcFailure) -> StatusCode {
    match failure {
        OidcFailure::BadConfig(_) | OidcFailure::Client(_) => StatusCode::INTERNAL_SERVER_ERROR,
        OidcFailure::Discovery(_) | OidcFailure::Exchange(_) | OidcFailure::MissingIdToken => {
            StatusCode::BAD_GATEWAY
        }
        OidcFailure::InvalidToken(_) => StatusCode::UNAUTHORIZED,
    }
}

/// Shared handler state: the account/identity backend plus OIDC config.
#[derive(Debug, Clone)]
pub struct OidcState<S = Store> {
    /// Account rows and identity links (Valkey in prod, fake in tests).
    pub accounts: S,
    /// Copied from [`ServeConfig`](bakasync_config::ServeConfig) at startup.
    pub config: OidcConfig,
}

impl<S> OidcState<S> {
    /// Build handler state from a backend and config.
    pub fn new(accounts: S, config: OidcConfig) -> Self {
        Self { accounts, config }
    }
}

/// Response type of the OIDC JSON handlers: a success or an RFC 9457 problem.
pub type OidcResponse = Response;

pub(crate) fn err(status: StatusCode, code: &str, message: &str) -> OidcResponse {
    problem_response(status, code, Some(message))
}

pub(crate) fn oidc_missing() -> OidcResponse {
    err(
        StatusCode::NOT_FOUND,
        "oidc_disabled",
        "OpenID Connect login is not configured",
    )
}

/// Problem response for an IdP-side failure: the stable code as `type`, and
/// the failure detail as `detail`.
fn failure_response(failure: &OidcFailure, fallback: &str) -> OidcResponse {
    let message = failure.detail().unwrap_or(fallback).to_owned();
    err(failure_status(failure), failure.code(), &message)
}

/// Run discovery, build the IdP authorize URL (PKCE S256, fresh `state` +
/// `nonce`), stash the pending login in the session, and redirect (302) to
/// the IdP. Shared by login and link (the link handler records
/// `link_for_uid` first, the callback branches on it). `502` when the IdP
/// is unreachable, `500` when the session is unwritable.
pub async fn begin_authorize(config: &OidcConfig, session: &Session) -> Response {
    let adapter = match NoProxyAdapter::new() {
        Ok(adapter) => adapter,
        Err(error) => {
            return failure_response(
                &OidcFailure::Client(format!("oidc http client failed: {error}")),
                "identity provider unavailable",
            )
            .into_response();
        }
    };
    let client = match discover_client(config, &adapter).await {
        Ok(client) => client,
        Err(failure) => {
            return failure_response(&failure, "identity provider unavailable").into_response();
        }
    };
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
    if save_pending(session, &pending).await.is_err() {
        return err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal_error",
            "authentication backend unavailable",
        )
        .into_response();
    }
    let Ok(location) = header::HeaderValue::from_str(auth_url.as_str()) else {
        return err(
            StatusCode::BAD_GATEWAY,
            "oidc_unavailable",
            "identity provider unavailable",
        )
        .into_response();
    };
    let mut headers = HeaderMap::new();
    headers.insert(header::LOCATION, location);
    (StatusCode::FOUND, headers, "").into_response()
}

/// Start OIDC login.
/// Discovers the provider, stashes the pending login in the session, and
/// redirects (302) to the IdP. `404` when OIDC is disabled, `502` when the
/// IdP is unreachable, `500` when the session is unwritable.
/// @route GET /api/auth/oidc/login
/// @tag Auth
/// @scope http
/// @security none
/// @operation-id oidc_login
/// @return 302: () "Redirect to the identity provider"
/// @return-header 302 Location: String required "IdP authorize URL"
/// @return 404: $ProblemBody application/problem+json "OIDC login is not configured"
/// @return 500: $ProblemBody application/problem+json "Session unwritable"
/// @return 502: $ProblemBody application/problem+json "Identity provider unreachable"
pub async fn login<S>(State(state): State<OidcState<S>>, session: Session) -> Response
where
    S: OidcStore + Clone + Send + Sync + 'static,
{
    if !state.config.enabled {
        return oidc_missing().into_response();
    }
    begin_authorize(&state.config, &session).await
}

/// Finish OIDC login.
/// Validates `state`, exchanges the code, and verifies the ID token
/// (signature + `nonce`); then attaches the identity to the link target
/// or finds-or-creates the account and creates the session. `404` when
/// OIDC is disabled.
/// @route GET /api/auth/oidc/callback
/// @tag Auth
/// @scope http
/// @security none
/// @operation-id oidc_callback
/// @query-params $CallbackQuery
/// @return 200: $AuthUser "Logged in, linked, or found account"
/// @return 400: $ProblemBody application/problem+json "Missing code/state or state mismatch"
/// @return 401: $ProblemBody application/problem+json "Provider refused, or session changed mid-link"
/// @return 403: $ProblemBody application/problem+json "Account disabled, or identity linked elsewhere"
/// @return 404: $ProblemBody application/problem+json "OIDC login is not configured"
/// @return 409: $ProblemBody application/problem+json "Identity already linked to another account"
/// @return 500: $ProblemBody application/problem+json "Backend or session failure"
/// @return 502: $ProblemBody application/problem+json "Code exchange failed"
#[allow(clippy::too_many_lines)] // OAuth callback stages share the pending login and link state.
pub async fn callback<S>(
    State(state): State<OidcState<S>>,
    session: Session,
    Query(query): Query<CallbackQuery>,
) -> OidcResponse
where
    S: OidcStore + OidcLinkStore + AccountRepo + IdentityRepo + Clone + Send + Sync + 'static,
{
    if !state.config.enabled {
        return oidc_missing();
    }
    if query.error.is_some() {
        return err(
            StatusCode::UNAUTHORIZED,
            "oidc_provider_error",
            "identity provider refused the login",
        );
    }
    let (Some(code), Some(received_state)) = (query.code, query.state) else {
        return err(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "missing code or state",
        );
    };
    // Consumed before the pending login: a failed callback must clear the
    // marker so a later plain login is never treated as a link.
    let link_for_uid = take_link_for(&session).await;
    // One-time use: consumed even when the state check below fails, so a
    // mismatched state cannot be retried against a fresh callback.
    let Some(pending) = take_pending(&session).await else {
        return err(
            StatusCode::BAD_REQUEST,
            "invalid_state",
            "no pending OpenID Connect login",
        );
    };
    if pending.state != received_state {
        return err(StatusCode::BAD_REQUEST, "invalid_state", "state mismatch");
    }
    let adapter = match NoProxyAdapter::new() {
        Ok(adapter) => adapter,
        Err(error) => {
            return failure_response(
                &OidcFailure::Client(format!("oidc http client failed: {error}")),
                "identity provider unavailable",
            );
        }
    };
    let client = match discover_client(&state.config, &adapter).await {
        Ok(client) => client,
        Err(failure) => {
            return failure_response(&failure, "identity provider unavailable");
        }
    };
    let (sub, preferred) = match exchange_code_for_claims(
        &client,
        &adapter,
        code,
        pending.pkce_verifier.clone(),
        &pending.nonce,
    )
    .await
    {
        Ok(claims) => claims,
        Err(failure) => {
            return failure_response(&failure, "code exchange failed");
        }
    };
    // A link callback attaches the verified identity to the session user
    // recorded by `GET /api/auth/oidc/link`; no account is created and the
    // existing login behavior below stays for plain logins.
    if let Some(link_uid) = link_for_uid {
        return oidc_link::link_callback(&state, &session, &link_uid, &sub).await;
    }
    let outcome = match find_or_create_account(&state.accounts, preferred.as_deref(), &sub).await {
        Ok(outcome) => outcome,
        Err(FindOrCreateError::Store(_) | FindOrCreateError::RowMissing) => {
            return err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal_error",
                "authentication backend unavailable",
            );
        }
        Err(FindOrCreateError::UsernameExhausted) => {
            return err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal_error",
                "could not allocate a username",
            );
        }
    };
    let account = match &outcome {
        FindOrCreateOutcome::Found { account } | FindOrCreateOutcome::Created { account } => {
            account
        }
    };
    if account.disabled {
        return err(
            StatusCode::FORBIDDEN,
            "account_disabled",
            "account is disabled",
        );
    }
    if login_session(&session, &account.uid).await.is_err() {
        return err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal_error",
            "authentication backend unavailable",
        );
    }
    (
        StatusCode::OK,
        Json(AuthUser {
            uid: account.uid.clone(),
            username: account.username.clone(),
            site_role: account.site_role.clone(),
        }),
    )
        .into_response()
}

/// Routes for the OIDC endpoints: login, callback, and (for logged-in
/// users) link/unlink. The caller wraps the merged app in the
/// [`session_layer`](crate::session::layer::session_layer) middleware; the
/// routes answer 404 themselves when OIDC is disabled.
pub fn router<S>(state: OidcState<S>) -> Router
where
    S: OidcStore + OidcLinkStore + AccountRepo + IdentityRepo + Clone + Send + Sync + 'static,
{
    Router::new()
        .route("/auth/oidc/login", get(login::<S>))
        .route("/auth/oidc/callback", get(callback::<S>))
        .route(
            "/auth/oidc/link",
            get(oidc_link::link::<S>).delete(oidc_link::unlink::<S>),
        )
        .with_state(state)
}
