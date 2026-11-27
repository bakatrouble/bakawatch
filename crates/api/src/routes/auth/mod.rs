//! Local-account HTTP API: `POST /api/auth/register`,
//! `POST /api/auth/login`, `POST /api/auth/logout`, and the public
//! `GET /api/auth/policy` password rules.
//!
//! Login checks the throttle first
//! ([`bakawatch_auth::throttle::check_login_throttle`], called from
//! [`bakawatch_auth::local::flow::login`]), then looks
//! the user up; unknown users and wrong passwords get the same `401`
//! `invalid_credentials` body so enumeration learns nothing. Disabled
//! accounts are refused with `403`. Any store error denies (fail-closed).

pub mod oidc;
pub mod oidc_link;

use bakawatch_schema::http::{AuthPolicy, LogoutResponse};
use std::net::IpAddr;

use axum::{
    Json, Router,
    extract::{FromRequestParts, State},
    http::{HeaderMap, StatusCode, header, request::Parts},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::Serialize;
use tower_sessions::Session;

use crate::routes::transport::problem::{problem_response, problem_response_with_headers};
use bakawatch_auth::config::AuthArgs;
use bakawatch_auth::local::effective_password_min;
use bakawatch_auth::local::flow::{self, LoginRefusal, RegisterRefusal};
use bakawatch_ratelimit::keys::{ClientIpExtractor, peer_ip};
use bakawatch_schema::http::{AuthUser, Credentials};
use bakawatch_store::Store;

/// Shared `invalid username or password` error code: identical for unknown
/// users and wrong passwords.
pub const INVALID_CREDENTIALS: &str = "invalid_credentials";

/// Config knobs this API reads (copied out of [`AuthArgs`] so handlers
/// never re-read env themselves).
#[derive(Debug, Clone)]
pub struct AuthConfig {
    /// `LOCAL_AUTH_ENABLED`; when false every endpoint here is `403`.
    pub local_auth_enabled: bool,
    /// `PASSWORD_MIN_LENGTH` (raised to the floor of 8).
    pub password_min_length: u32,
}

impl From<&AuthArgs> for AuthConfig {
    fn from(cfg: &AuthArgs) -> Self {
        Self {
            local_auth_enabled: cfg.local_auth_enabled,
            password_min_length: cfg.password_min_length,
        }
    }
}

/// Shared handler state: the connected store, config, and the client-IP
/// resolver the login throttle keys on.
#[derive(Debug, Clone)]
pub struct AuthState {
    /// The store: accounts and the login throttle counters.
    pub store: Store,
    /// Copied from [`AuthArgs`] at startup.
    pub config: AuthConfig,
    /// Trusted-proxy policy; the default trusts no proxy.
    pub client_ip: ClientIpExtractor,
}

impl AuthState {
    /// Build handler state from the store and config.
    #[must_use]
    pub fn new(store: Store, config: AuthConfig) -> Self {
        Self {
            store,
            config,
            client_ip: ClientIpExtractor::new(),
        }
    }

    /// Key the login throttle on `client_ip` (the configured trusted proxies).
    #[must_use]
    pub fn with_client_ip(mut self, client_ip: ClientIpExtractor) -> Self {
        self.client_ip = client_ip;
        self
    }
}

/// Response type of the auth handlers: a JSON success or an RFC 9457
/// problem (see [`crate::routes::transport::problem`]).
pub type AuthResponse = Response;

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

/// The throttle key for a login: the resolved client address, or `"unknown"`
/// when it cannot be resolved (no peer, or a trusted proxy without a usable
/// `X-Forwarded-For`).
fn client_ip(resolver: &ClientIpExtractor, client: &ClientIp, headers: &HeaderMap) -> String {
    client
        .0
        .and_then(|peer| resolver.resolve(peer, headers))
        .map_or_else(|| "unknown".to_owned(), |ip| ip.to_string())
}

/// Client address that never rejects: `Some` when the server was built
/// with `into_make_service_with_connect_info`, `None` (throttled under the
/// `"unknown"` bucket) otherwise. axum has no `Option<ConnectInfo>`
/// extractor, hence this wrapper.
pub struct ClientIp(pub Option<IpAddr>);

#[allow(
    clippy::unused_async_trait_impl,
    reason = "axum extractor trait requires async; this one only reads extensions."
)]
impl<S: Send + Sync> FromRequestParts<S> for ClientIp {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        Ok(Self(peer_ip(&parts.extensions)))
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
pub async fn register(
    State(state): State<AuthState>,
    session: Session,
    Json(body): Json<Credentials>,
) -> AuthResponse {
    let result = flow::register(
        &state.store,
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
pub async fn login(
    State(state): State<AuthState>,
    session: Session,
    client: ClientIp,
    headers: HeaderMap,
    Json(body): Json<Credentials>,
) -> AuthResponse {
    let ip = client_ip(&state.client_ip, &client, &headers);
    let result = flow::login(
        &state.store,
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
pub async fn logout(State(state): State<AuthState>, session: Session) -> AuthResponse {
    if !state.config.local_auth_enabled {
        return err(
            StatusCode::FORBIDDEN,
            "local_auth_disabled",
            "local accounts are disabled",
        );
    }
    match flow::logout(&session).await {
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

/// Read the local-account password rules.
/// Always `200`; no session or account is needed, so clients can validate
/// before they register or change a password.
/// @route GET /api/auth/policy
/// @tag Auth
/// @scope http
/// @security none
/// @return 200: $AuthPolicy application/json "Password rules the server enforces"
pub async fn policy(State(state): State<AuthState>) -> Json<AuthPolicy> {
    Json(AuthPolicy {
        password_min_length: effective_password_min(state.config.password_min_length),
    })
}

/// Routes for the local-auth endpoints. The caller wraps the merged app in
/// the [`session_layer`](crate::session::session_layer) middleware.
pub fn router(state: AuthState) -> Router {
    Router::new()
        .route("/auth/register", post(register))
        .route("/auth/login", post(login))
        .route("/auth/logout", post(logout))
        .route("/auth/policy", get(policy))
        .with_state(state)
}
