//! Local-account HTTP API: `POST /api/auth/register`,
//! `POST /api/auth/login`, `POST /api/auth/logout`.
//!
//! Login checks the throttle first
//! ([`crate::throttle::check_login_throttle`]), then looks
//! the user up; unknown users and wrong passwords get the same `401`
//! `invalid_credentials` body so enumeration learns nothing. Disabled
//! accounts are refused with `403`. Any store error denies (fail-closed).

use std::net::SocketAddr;

use axum::{
    Json, Router,
    extract::{ConnectInfo, FromRequestParts, State},
    http::{HeaderMap, StatusCode, header, request::Parts},
    response::{IntoResponse, Response},
    routing::post,
};
use serde::Serialize;
use tower_sessions::Session;

use crate::routes::http_problem::{problem_response, problem_response_with_headers};
use crate::schema::auth::{AuthUser, Credentials};
use bakasync_auth::local_flow::{self, LoginRefusal, RegisterRefusal};
use bakasync_config::ServeConfig;
use bakasync_domain::accounts::AccountRepo;
use bakasync_store::throttle::ThrottleStore;
use bakasync_store::valkey::Store;

/// Shared `invalid username or password` error code: identical for unknown
/// users and wrong passwords.
pub const INVALID_CREDENTIALS: &str = "invalid_credentials";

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

/// Response type of the auth handlers: a JSON success or an RFC 9457
/// problem (see [`crate::routes::http_problem`]).
pub type AuthResponse = Response;

/// Success body for `POST /api/auth/logout`.
/// @openapi
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct LogoutResponse {
    /// Always `true` when logout succeeds.
    pub ok: bool,
}

fn ok<T: Serialize>(status: StatusCode, body: T) -> AuthResponse {
    (status, Json(body)).into_response()
}

fn err(status: StatusCode, code: &str, message: &str) -> AuthResponse {
    problem_response(status, code, Some(message))
}

fn internal_error() -> AuthResponse {
    err(
        StatusCode::INTERNAL_SERVER_ERROR,
        "internal_error",
        "authentication backend unavailable",
    )
}

fn client_ip(client: &ClientIp) -> String {
    client
        .0
        .map_or_else(|| "unknown".to_owned(), |addr| addr.ip().to_string())
}

/// Client address that never rejects: `Some` when the server was built
/// with `into_make_service_with_connect_info`, `None` (throttled under the
/// `"unknown"` bucket) otherwise. axum has no `Option<ConnectInfo>`
/// extractor, hence this wrapper.
pub struct ClientIp(pub Option<SocketAddr>);

#[allow(clippy::unused_async_trait_impl)] // axum extractor trait requires async; this one only reads extensions.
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

/// Register a local account.
/// Validates the name, claims it atomically, hashes the password, and
/// creates the session. `201` with the user; `409` on a taken name
/// (any case); `400` on bad input; `403` when local auth is off.
/// @route POST /api/auth/register
/// @tag Auth
/// @scope http
/// @security none
/// @body $Credentials "Username and password"
/// @return 201: $AuthUser "Account created; session set"
/// @return 400: $ProblemBody application/problem+json "Invalid username or short password"
/// @return 403: $ProblemBody application/problem+json "Local accounts are disabled"
/// @return 409: $ProblemBody application/problem+json "Username is already taken"
/// @return 500: $ProblemBody application/problem+json "Authentication backend unavailable"
pub async fn register<S>(
    State(state): State<AuthState<S>>,
    session: Session,
    Json(body): Json<Credentials>,
) -> AuthResponse
where
    S: AccountRepo + Clone + Send + Sync + 'static,
{
    let result = local_flow::register(
        &state.accounts,
        &session,
        state.config.local_auth_enabled,
        state.config.password_min_length,
        &body.username,
        &body.password,
    )
    .await;
    match result {
        Ok(user) => ok(
            StatusCode::CREATED,
            AuthUser {
                uid: user.uid,
                username: user.username,
                site_role: user.site_role,
            },
        ),
        Err(refusal) => register_refusal_response(refusal),
    }
}

/// Log in with username and password.
/// Throttle check first, then lookup + verify with a uniform `401` for
/// unknown users and wrong passwords. Disabled accounts get `403`.
/// Success creates the session.
/// @route POST /api/auth/login
/// @tag Auth
/// @scope http
/// @security none
/// @body $Credentials "Username and password"
/// @return 200: $AuthUser "Logged in; session set"
/// @return 401: $ProblemBody application/problem+json "Invalid username or password"
/// @return 403: $ProblemBody application/problem+json "Local accounts disabled, or account disabled"
/// @return 429: $ProblemBody application/problem+json "Too many login attempts"
/// @return-header 429 Retry-After: String required "Seconds until the client may retry"
/// @return 500: $ProblemBody application/problem+json "Authentication backend unavailable"
pub async fn login<S>(
    State(state): State<AuthState<S>>,
    session: Session,
    client: ClientIp,
    Json(body): Json<Credentials>,
) -> AuthResponse
where
    S: AccountRepo + ThrottleStore + Clone + Send + Sync + 'static,
{
    let ip = client_ip(&client);
    let result = local_flow::login(
        &state.accounts,
        &session,
        state.config.local_auth_enabled,
        &ip,
        &body.username,
        &body.password,
    )
    .await;
    match result {
        Ok(user) => ok(
            StatusCode::OK,
            AuthUser {
                uid: user.uid,
                username: user.username,
                site_role: user.site_role,
            },
        ),
        Err(refusal) => login_refusal_response(refusal),
    }
}

/// Log out.
/// Destroys the session.
/// Always `200` while local auth is on.
/// @route POST /api/auth/logout
/// @tag Auth
/// @scope http
/// @security none
/// @return 200: $LogoutResponse "Logged out"
/// @return 403: $ProblemBody application/problem+json "Local accounts are disabled"
/// @return 500: $ProblemBody application/problem+json "Authentication backend unavailable"
pub async fn logout<S>(State(state): State<AuthState<S>>, session: Session) -> AuthResponse
where
    S: AccountRepo + Clone + Send + Sync + 'static,
{
    if !state.config.local_auth_enabled {
        return err(
            StatusCode::FORBIDDEN,
            "local_auth_disabled",
            "local accounts are disabled",
        );
    }
    match local_flow::logout(&session).await {
        Ok(()) => ok(StatusCode::OK, LogoutResponse { ok: true }),
        Err(_) => internal_error(),
    }
}

/// Uniform body for unknown users and wrong passwords.
fn register_refusal_response(refusal: RegisterRefusal) -> AuthResponse {
    match refusal {
        RegisterRefusal::Disabled => err(
            StatusCode::FORBIDDEN,
            "local_auth_disabled",
            "local accounts are disabled",
        ),
        RegisterRefusal::InvalidUsername(message) => {
            err(StatusCode::BAD_REQUEST, "invalid_username", &message)
        }
        RegisterRefusal::PasswordTooShort { min } => err(
            StatusCode::BAD_REQUEST,
            "password_too_short",
            &format!("password must be at least {min} characters"),
        ),
        RegisterRefusal::NameTaken => err(
            StatusCode::CONFLICT,
            "username_taken",
            "username is already taken",
        ),
        RegisterRefusal::Internal => internal_error(),
    }
}

fn login_refusal_response(refusal: LoginRefusal) -> AuthResponse {
    match refusal {
        LoginRefusal::Disabled => err(
            StatusCode::FORBIDDEN,
            "local_auth_disabled",
            "local accounts are disabled",
        ),
        LoginRefusal::Throttled { retry_after_secs } => {
            let mut headers = HeaderMap::new();
            headers.insert(
                header::RETRY_AFTER,
                retry_after_secs
                    .to_string()
                    .parse()
                    .unwrap_or_else(|_| header::HeaderValue::from_static("60")),
            );
            problem_response_with_headers(
                StatusCode::TOO_MANY_REQUESTS,
                "too_many_attempts",
                Some("too many login attempts, try again later"),
                &headers,
            )
        }
        LoginRefusal::InvalidCredentials => uniform_denial(),
        LoginRefusal::AccountDisabled => err(
            StatusCode::FORBIDDEN,
            "account_disabled",
            "account is disabled",
        ),
        LoginRefusal::Internal => internal_error(),
    }
}

fn uniform_denial() -> AuthResponse {
    err(
        StatusCode::UNAUTHORIZED,
        INVALID_CREDENTIALS,
        "invalid username or password",
    )
}

/// Routes for the three local-auth endpoints. The caller wraps the merged
/// app in the [`session_layer`](crate::session::layer::session_layer) middleware.
pub fn router<S>(state: AuthState<S>) -> Router
where
    S: AccountRepo + ThrottleStore + Clone + Send + Sync + 'static,
{
    Router::new()
        .route("/auth/register", post(register::<S>))
        .route("/auth/login", post(login::<S>))
        .route("/auth/logout", post(logout::<S>))
        .with_state(state)
}
