//! OIDC login endpoints (`PLAN.md` §2.2): `GET /api/auth/oidc/login` and
//! `GET /api/auth/oidc/callback`.
//!
//! The login handler runs discovery from `OIDC_ISSUER`, builds an authorize
//! URL (PKCE S256, fresh `state` + `nonce`), stores the pending secrets in
//! the session ([`PendingLogin`](super::oidc_flow::PendingLogin)), and
//! redirects (302) to the IdP. The callback handler validates `state`,
//! exchanges the code and verifies the ID token
//! ([`exchange_code_for_claims`](super::oidc_provider::exchange_code_for_claims)),
//! then finds the account by `user:identity:{provider}:{sub}` or creates one
//! ([`find_or_create_account`](super::oidc_flow::find_or_create_account))
//! and creates the session — the same `bakasync_session` cookie as local
//! login ([`login_session`](super::sessions::login_session)).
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
use serde::Deserialize;
use serde_json::{Value, json};
use tower_sessions::Session;

use super::oidc_flow::{
    FindOrCreateError, FindOrCreateOutcome, OidcConfig, PendingLogin, find_or_create_account,
    save_pending, take_pending,
};
use super::oidc_identity::OidcStore;
use super::oidc_link::{self, OidcLinkStore};
use super::oidc_provider::{
    NoProxyAdapter, OidcFailure, discover_client, exchange_code_for_claims,
};
use super::routes::AuthUser;
use super::sessions::login_session;
use crate::storage::valkey::Store;
use crate::storage::{AccountRepo, IdentityRepo};

/// Shared handler state: the account/identity backend plus OIDC config.
#[derive(Debug, Clone)]
pub struct OidcState<S = Store> {
    /// Account rows and identity links (Valkey in prod, fake in tests).
    pub accounts: S,
    /// Copied from [`ServeConfig`](crate::config::ServeConfig) at startup.
    pub config: OidcConfig,
}

impl<S> OidcState<S> {
    /// Build handler state from a backend and config.
    pub fn new(accounts: S, config: OidcConfig) -> Self {
        Self { accounts, config }
    }
}

/// Concrete response shape so tests can call the callback directly.
pub type OidcResponse = (StatusCode, HeaderMap, Json<Value>);

pub(crate) fn err(status: StatusCode, code: &str, message: &str) -> OidcResponse {
    (
        status,
        HeaderMap::new(),
        Json(json!({ "error": code, "message": message })),
    )
}

pub(crate) fn oidc_missing() -> OidcResponse {
    err(
        StatusCode::NOT_FOUND,
        "oidc_disabled",
        "OpenID Connect login is not configured",
    )
}

/// Response for an IdP-side failure: the stable `error` code plus the
/// failure detail in `message`.
fn failure_response(failure: &OidcFailure, fallback: &str) -> OidcResponse {
    let message = failure.detail().unwrap_or(fallback).to_owned();
    err(failure.status(), failure.code(), &message)
}

/// Run discovery, build the IdP authorize URL (PKCE S256, fresh `state` +
/// `nonce`), stash the pending login in the session, and redirect (302) to
/// the IdP. Shared by login and link (the link handler records
/// `link_for_uid` first, the callback branches on it). `502` when the IdP
/// is unreachable, `500` when the session is unwritable.
pub async fn begin_authorize(config: &OidcConfig, session: &Session) -> Response {
    let adapter = NoProxyAdapter::new();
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

/// `GET /api/auth/oidc/login`: discover, stash the pending login in the
/// session, and redirect (302) to the IdP. `404` when OIDC is disabled,
/// `502` when the IdP is unreachable, `500` when the session is unwritable.
#[utoipa::path(
    get,
    path = "/api/auth/oidc/login",
    operation_id = "oidc_login",
    responses(
        (status = 302, description = "Redirect to the identity provider"),
        (status = 404, description = "OIDC login is not configured", body = serde_json::Value),
        (status = 500, description = "Session unwritable", body = serde_json::Value),
        (status = 502, description = "Identity provider unreachable", body = serde_json::Value)
    )
)]
pub async fn login<S>(State(state): State<OidcState<S>>, session: Session) -> Response
where
    S: OidcStore + Clone + Send + Sync + 'static,
{
    if !state.config.enabled {
        return oidc_missing().into_response();
    }
    begin_authorize(&state.config, &session).await
}

/// Callback query: either `code` + `state`, or an IdP-side `error`.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct CallbackQuery {
    /// Authorization code on success.
    pub code: Option<String>,
    /// Must equal the pending login's `state`.
    pub state: Option<String>,
    /// IdP-side failure (e.g. `access_denied`).
    pub error: Option<String>,
}

/// `GET /api/auth/oidc/callback`: validate `state`, exchange the code,
/// verify the ID token (signature + `nonce`), then either attach the
/// identity to the link target (when the session carries `link_for_uid`
/// from `GET /api/auth/oidc/link`) or find-or-create the account, and
/// create the session. `404` when OIDC is disabled.
#[utoipa::path(
    get,
    path = "/api/auth/oidc/callback",
    operation_id = "oidc_callback",
    params(
        ("code" = Option<String>, Query, description = "Authorization code on success"),
        ("state" = Option<String>, Query, description = "Must equal the pending login state"),
        ("error" = Option<String>, Query, description = "IdP-side failure")
    ),
    responses(
        (status = 200, description = "Logged in, linked, or found account", body = AuthUser),
        (status = 400, description = "Missing code/state or state mismatch", body = serde_json::Value),
        (status = 401, description = "Provider refused, or session changed mid-link", body = serde_json::Value),
        (status = 403, description = "Account disabled, or identity linked elsewhere", body = serde_json::Value),
        (status = 404, description = "OIDC login is not configured", body = serde_json::Value),
        (status = 409, description = "Identity already linked to another account", body = serde_json::Value),
        (status = 500, description = "Backend or session failure", body = serde_json::Value),
        (status = 502, description = "Code exchange failed", body = serde_json::Value)
    )
)]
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
    let (code, received_state) = match (query.code, query.state) {
        (Some(code), Some(state)) => (code, state),
        _ => {
            return err(
                StatusCode::BAD_REQUEST,
                "invalid_request",
                "missing code or state",
            );
        }
    };
    // Consumed before the pending login: a failed callback must clear the
    // marker so a later plain login is never treated as a link.
    let link_for_uid = oidc_link::take_link_for(&session).await;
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
    let adapter = NoProxyAdapter::new();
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
        Err(FindOrCreateError::Store(_)) => {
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
        HeaderMap::new(),
        Json(json!(AuthUser {
            uid: account.uid.clone(),
            username: account.username.clone(),
            site_role: account.site_role.clone(),
        })),
    )
}

/// Routes for the OIDC endpoints: login, callback, and (for logged-in
/// users) link/unlink. The caller wraps the merged app in the
/// [`session_layer`](super::sessions::session_layer) middleware; the
/// routes answer 404 themselves when OIDC is disabled.
pub fn router<S>(state: OidcState<S>) -> Router
where
    S: OidcStore + OidcLinkStore + AccountRepo + IdentityRepo + Clone + Send + Sync + 'static,
{
    Router::new()
        .route("/api/auth/oidc/login", get(login::<S>))
        .route("/api/auth/oidc/callback", get(callback::<S>))
        .route(
            "/api/auth/oidc/link",
            get(oidc_link::link::<S>).delete(oidc_link::unlink::<S>),
        )
        .with_state(state)
}
