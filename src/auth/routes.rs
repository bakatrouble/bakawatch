//! Local-account HTTP API (`PLAN.md` §2.2): `POST /api/auth/register`,
//! `POST /api/auth/login`, `POST /api/auth/logout`.
//!
//! Login checks the throttle first ([`check_login_throttle`]), then looks
//! the user up; unknown users and wrong passwords get the same `401`
//! `invalid_credentials` body so enumeration learns nothing. Disabled
//! accounts are refused with `403`. Any store error denies (fail-closed).

use std::net::SocketAddr;

use axum::{
    Json, Router,
    extract::{ConnectInfo, FromRequestParts, State},
    http::{HeaderMap, StatusCode, header, request::Parts},
    routing::post,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tower_sessions::Session;

use super::accounts::{self, AccountStore, RegisterOutcome};
use super::local;
use super::sessions;
use crate::config::ServeConfig;
use crate::ratelimit::throttle::{self, ThrottleStore};
use crate::realtime::argon::{hash_account_password_async, verify_account_password_async};
use crate::store::Store;

/// Shared `invalid username or password` error code: identical for unknown
/// users and wrong passwords.
pub const INVALID_CREDENTIALS: &str = "invalid_credentials";

/// Register request body.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct RegisterRequest {
    /// 3–32 chars, `[a-zA-Z0-9_.-]`; unique case-insensitively.
    pub username: String,
    /// At least [`effective_password_min`](local::effective_password_min).
    pub password: String,
}

/// Login request body.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct LoginRequest {
    /// Matched case-insensitively.
    pub username: String,
    /// Checked with argon2id constant-time verify.
    pub password: String,
}

/// Success body for register (`201`) and login (`200`).
#[derive(Debug, Serialize, Deserialize, utoipa::ToSchema)]
pub struct AuthUser {
    /// The claimed `user:{uid}` id.
    pub uid: String,
    /// Username as registered (case preserved).
    pub username: String,
    /// Site role (`user` here; `admin` is set elsewhere, §2.10).
    #[serde(rename = "siteRole")]
    pub site_role: String,
}

/// Config knobs this API reads (copied out of [`ServeConfig`] so handlers
/// never re-read env themselves).
#[derive(Debug, Clone)]
pub struct AuthConfig {
    /// `LOCAL_AUTH_ENABLED`; when false every endpoint here is `403`.
    pub local_auth_enabled: bool,
    /// `PASSWORD_MIN_LENGTH` (raised to the floor of 8).
    pub password_min_length: u32,
}

impl From<&ServeConfig> for AuthConfig {
    fn from(cfg: &ServeConfig) -> Self {
        Self {
            local_auth_enabled: cfg.local_auth_enabled,
            password_min_length: cfg.password_min_length,
        }
    }
}

/// Shared handler state: the account/throttle backend plus config.
#[derive(Debug, Clone)]
pub struct AuthState<S = Store> {
    /// Account rows and login-throttle counters (Valkey in prod, fake in tests).
    pub accounts: S,
    /// Copied from [`ServeConfig`] at startup.
    pub config: AuthConfig,
}

impl<S> AuthState<S> {
    /// Build handler state from a backend and config.
    pub fn new(accounts: S, config: AuthConfig) -> Self {
        Self { accounts, config }
    }
}

/// Concrete response shape so tests can call handlers directly.
pub type AuthResponse = (StatusCode, HeaderMap, Json<Value>);

fn ok(status: StatusCode, body: Value) -> AuthResponse {
    (status, HeaderMap::new(), Json(body))
}

fn err(status: StatusCode, code: &str, message: &str) -> AuthResponse {
    (
        status,
        HeaderMap::new(),
        Json(json!({ "error": code, "message": message })),
    )
}

fn internal_error() -> AuthResponse {
    err(
        StatusCode::INTERNAL_SERVER_ERROR,
        "internal_error",
        "authentication backend unavailable",
    )
}

fn client_ip(client: ClientIp) -> String {
    client
        .0
        .map(|addr| addr.ip().to_string())
        .unwrap_or_else(|| "unknown".to_owned())
}

/// Client address that never rejects: `Some` when the server was built
/// with `into_make_service_with_connect_info`, `None` (throttled under the
/// `"unknown"` bucket) otherwise. axum has no `Option<ConnectInfo>`
/// extractor, hence this wrapper.
pub struct ClientIp(pub Option<SocketAddr>);

impl<S: Send + Sync> FromRequestParts<S> for ClientIp {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        Ok(Self(
            parts
                .extensions
                .get::<ConnectInfo<SocketAddr>>()
                .map(|c| c.0),
        ))
    }
}

/// `POST /api/auth/register`: validate, claim the name atomically, hash
/// the password, create the session. `201` + user, `409` on a taken name
/// (any case), `400` on bad input, `403` when local auth is off.
#[utoipa::path(
    post,
    path = "/api/auth/register",
    request_body = RegisterRequest,
    responses(
        (status = 201, description = "Account created; session set", body = AuthUser),
        (status = 400, description = "Invalid username or short password", body = serde_json::Value),
        (status = 403, description = "Local accounts are disabled", body = serde_json::Value),
        (status = 409, description = "Username is already taken", body = serde_json::Value),
        (status = 500, description = "Authentication backend unavailable", body = serde_json::Value)
    )
)]
pub async fn register<S>(
    State(state): State<AuthState<S>>,
    session: Session,
    Json(body): Json<RegisterRequest>,
) -> AuthResponse
where
    S: AccountStore + Clone + Send + Sync + 'static,
{
    if !state.config.local_auth_enabled {
        return err(
            StatusCode::FORBIDDEN,
            "local_auth_disabled",
            "local accounts are disabled",
        );
    }
    if let Err(e) = local::validate_username(&body.username) {
        return err(StatusCode::BAD_REQUEST, "invalid_username", &e.to_string());
    }
    let min = local::effective_password_min(state.config.password_min_length);
    if (body.password.chars().count() as u32) < min {
        return err(
            StatusCode::BAD_REQUEST,
            "password_too_short",
            &format!("password must be at least {min} characters"),
        );
    }
    let hash = match hash_account_password_async(&body.password).await {
        Ok(hash) => hash,
        Err(_) => return internal_error(),
    };
    let outcome = match accounts::register_account(&state.accounts, &body.username, &hash).await {
        Ok(outcome) => outcome,
        Err(_) => return internal_error(),
    };
    match outcome {
        RegisterOutcome::NameTaken => {
            tracing::debug!(outcome = "username_taken", user = %crate::telemetry::redact("username", &body.username), "auth register");
            err(
                StatusCode::CONFLICT,
                "username_taken",
                "username is already taken",
            )
        }
        RegisterOutcome::Created { uid } => {
            if sessions::login_session(&session, &uid).await.is_err() {
                return internal_error();
            }
            tracing::info!(outcome = "created", user = %crate::telemetry::redact("username", &body.username), "auth register");
            ok(
                StatusCode::CREATED,
                json!(AuthUser {
                    uid,
                    username: body.username,
                    site_role: accounts::SITE_ROLE_USER.to_owned(),
                }),
            )
        }
    }
}

/// `POST /api/auth/login`: throttle check first, then lookup + verify with
/// a uniform `401` for unknown users and wrong passwords. Disabled
/// accounts get `403`. Success creates the session.
#[utoipa::path(
    post,
    path = "/api/auth/login",
    request_body = LoginRequest,
    responses(
        (status = 200, description = "Logged in; session set", body = AuthUser),
        (status = 401, description = "Invalid username or password", body = serde_json::Value),
        (status = 403, description = "Local accounts disabled, or account disabled", body = serde_json::Value),
        (status = 429, description = "Too many login attempts", body = serde_json::Value),
        (status = 500, description = "Authentication backend unavailable", body = serde_json::Value)
    )
)]
pub async fn login<S>(
    State(state): State<AuthState<S>>,
    session: Session,
    client: ClientIp,
    Json(body): Json<LoginRequest>,
) -> AuthResponse
where
    S: AccountStore + ThrottleStore + Clone + Send + Sync + 'static,
{
    if !state.config.local_auth_enabled {
        return err(
            StatusCode::FORBIDDEN,
            "local_auth_disabled",
            "local accounts are disabled",
        );
    }
    let ip = client_ip(client);
    // Throttle before any lookup (fail-closed: a store error denies).
    match throttle::check_login_throttle(&state.accounts, &ip, &body.username).await {
        Err(_) => return internal_error(),
        Ok(decision) if !decision.allowed => {
            let mut headers = HeaderMap::new();
            headers.insert(
                header::RETRY_AFTER,
                decision
                    .retry_after_secs
                    .to_string()
                    .parse()
                    .unwrap_or_else(|_| header::HeaderValue::from_static("60")),
            );
            tracing::debug!(outcome = "throttled", retry_after_secs = decision.retry_after_secs, user = %crate::telemetry::redact("username", &body.username), "auth login");
            return (
                StatusCode::TOO_MANY_REQUESTS,
                headers,
                Json(json!({
                    "error": "too_many_attempts",
                    "message": "too many login attempts, try again later",
                    "retryAfterSecs": decision.retry_after_secs,
                })),
            );
        }
        Ok(_) => {}
    }
    let account = match accounts::find_account_by_name(&state.accounts, &body.username).await {
        Err(_) => return internal_error(),
        Ok(None) => {
            record_failure(&state.accounts, &ip, &body.username).await;
            tracing::debug!(outcome = "invalid_credentials", user = %crate::telemetry::redact("username", &body.username), "auth login");
            return uniform_denial();
        }
        Ok(Some(account)) => account,
    };
    if account.disabled {
        record_failure(&state.accounts, &ip, &body.username).await;
        tracing::debug!(outcome = "account_disabled", user = %crate::telemetry::redact("username", &body.username), "auth login");
        return err(
            StatusCode::FORBIDDEN,
            "account_disabled",
            "account is disabled",
        );
    }
    if account.password_hash.is_empty() {
        record_failure(&state.accounts, &ip, &body.username).await;
        tracing::debug!(outcome = "invalid_credentials", user = %crate::telemetry::redact("username", &body.username), "auth login");
        return uniform_denial();
    }
    match verify_account_password_async(&body.password, &account.password_hash).await {
        Ok(true) => {}
        Ok(false) => {
            record_failure(&state.accounts, &ip, &body.username).await;
            tracing::debug!(outcome = "invalid_credentials", user = %crate::telemetry::redact("username", &body.username), "auth login");
            return uniform_denial();
        }
        // Blocking failure: fail closed with 500, never a denial-shaped
        // 401 and never a login.
        Err(_) => return internal_error(),
    }
    if sessions::login_session(&session, &account.uid)
        .await
        .is_err()
    {
        return internal_error();
    }
    tracing::info!(outcome = "ok", user = %crate::telemetry::redact("username", &account.username), "auth login");
    ok(
        StatusCode::OK,
        json!(AuthUser {
            uid: account.uid,
            username: account.username,
            site_role: account.site_role,
        }),
    )
}

/// `POST /api/auth/logout`: destroy the session (record removed from
/// Valkey, cookie cleared). Always `200` while local auth is on.
#[utoipa::path(
    post,
    path = "/api/auth/logout",
    responses(
        (status = 200, description = "Logged out", body = serde_json::Value),
        (status = 403, description = "Local accounts are disabled", body = serde_json::Value),
        (status = 500, description = "Authentication backend unavailable", body = serde_json::Value)
    )
)]
pub async fn logout<S>(State(state): State<AuthState<S>>, session: Session) -> AuthResponse
where
    S: AccountStore + Clone + Send + Sync + 'static,
{
    if !state.config.local_auth_enabled {
        return err(
            StatusCode::FORBIDDEN,
            "local_auth_disabled",
            "local accounts are disabled",
        );
    }
    if sessions::destroy_session(&session).await.is_err() {
        return internal_error();
    }
    tracing::info!("auth logout");
    ok(StatusCode::OK, json!({ "ok": true }))
}

/// Uniform body for unknown users and wrong passwords.
fn uniform_denial() -> AuthResponse {
    err(
        StatusCode::UNAUTHORIZED,
        INVALID_CREDENTIALS,
        "invalid username or password",
    )
}

/// Best-effort failure accounting. Failures here must not change the
/// denial the caller already decided on.
async fn record_failure<S: ThrottleStore>(store: &S, ip: &str, username: &str) {
    let _ = throttle::record_login_failure(store, ip, username).await;
}

/// Routes for the three local-auth endpoints. The caller wraps the merged
/// app in the [`session_layer`](sessions::session_layer) middleware.
pub fn router<S>(state: AuthState<S>) -> Router
where
    S: AccountStore + ThrottleStore + Clone + Send + Sync + 'static,
{
    Router::new()
        .route("/api/auth/register", post(register::<S>))
        .route("/api/auth/login", post(login::<S>))
        .route("/api/auth/logout", post(logout::<S>))
        .with_state(state)
}
