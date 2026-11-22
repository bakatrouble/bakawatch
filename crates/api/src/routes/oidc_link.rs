//! OIDC link/unlink for logged-in users: `GET`
//! starts the PKCE flow with the uid recorded as `link_for_uid`; `DELETE`
//! drops the identity row unless it is the last login method (`400`).

use axum::{
    Json,
    extract::{Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Serialize;
use tower_sessions::Session;

use bakasync_auth::oidc_complete::{CallbackError, UnlinkError, begin_link};
use bakasync_domain::accounts::AccountRepo;
use bakasync_domain::identities::OIDC_PROVIDER;
use bakasync_store::IdentityRepo;

use super::oidc_routes::{OidcResponse, OidcState, begin_authorize, err, oidc_missing};
use crate::schema::oidc_link::ProviderSelect;

fn internal_error() -> OidcResponse {
    err(
        StatusCode::INTERNAL_SERVER_ERROR,
        "internal_error",
        "authentication backend unavailable",
    )
}

fn unauthenticated() -> OidcResponse {
    err(
        StatusCode::UNAUTHORIZED,
        "unauthenticated",
        "authentication required",
    )
}

/// Success body for `DELETE /api/auth/oidc/link`.
/// @openapi
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct UnlinkResponse {
    /// Always `true` when the identity is unlinked.
    pub ok: bool,
}

/// The HTTP response for a refused or failed unlink.
fn unlink_error_response(error: &UnlinkError) -> OidcResponse {
    match error {
        UnlinkError::UnknownProvider => err(
            StatusCode::NOT_FOUND,
            "unknown_provider",
            "no such identity provider",
        ),
        UnlinkError::Unauthenticated => unauthenticated(),
        UnlinkError::NotLinked => err(
            StatusCode::NOT_FOUND,
            "identity_not_linked",
            "no linked identity for this provider",
        ),
        UnlinkError::LastLoginMethod => err(
            StatusCode::BAD_REQUEST,
            "last_login_method",
            "add a password before unlinking the last login method",
        ),
        UnlinkError::Store => internal_error(),
    }
}

/// Link an OIDC identity.
/// Requires a session. Records the user as the link target, then starts
/// the same PKCE redirect as login.
/// @route GET /api/auth/oidc/link
/// @tag Auth
/// @scope http
/// @security sessionCookie
/// @operation-id oidc_link
/// @return 302: () "Redirect to the identity provider"
/// @return-header 302 Location: String required "IdP authorize URL"
/// @return 401: $ProblemBody application/problem+json "No session"
/// @return 404: $ProblemBody application/problem+json "OIDC login is not configured"
/// @return 500: $ProblemBody application/problem+json "Session unwritable"
/// @return 502: $ProblemBody application/problem+json "Identity provider unreachable"
pub async fn link<S>(State(state): State<OidcState<S>>, session: Session) -> Response
where
    S: AccountRepo + IdentityRepo + Clone + Send + Sync + 'static,
{
    if !state.config.enabled {
        return oidc_missing().into_response();
    }
    match begin_link(&state.accounts, &session).await {
        Ok(()) => begin_authorize(&state.config, &session).await,
        Err(CallbackError::UnknownAccount) => unauthenticated().into_response(),
        Err(_) => internal_error().into_response(),
    }
}

/// Unlink an OIDC identity.
/// Requires a session. `400` when the unlink would leave no login method,
/// `404` when nothing is linked.
/// @route DELETE /api/auth/oidc/link
/// @tag Auth
/// @scope http
/// @security sessionCookie
/// @operation-id oidc_unlink
/// @query-param provider: String optional "Identity provider; defaults to oidc"
/// @body optional $ProviderSelect "Provider selector as a JSON body"
/// @return 200: $UnlinkResponse "Identity unlinked"
/// @return 400: $ProblemBody application/problem+json "Last login method, or unknown provider"
/// @return 401: $ProblemBody application/problem+json "No session"
/// @return 404: $ProblemBody application/problem+json "Nothing linked, or OIDC disabled"
/// @return 500: $ProblemBody application/problem+json "Authentication backend unavailable"
pub async fn unlink<S>(
    State(state): State<OidcState<S>>,
    session: Session,
    Query(query): Query<ProviderSelect>,
    body: Option<Json<ProviderSelect>>,
) -> OidcResponse
where
    S: AccountRepo + IdentityRepo + Clone + Send + Sync + 'static,
{
    if !state.config.enabled {
        return oidc_missing();
    }
    let provider = query
        .provider
        .or_else(|| body.and_then(|b| b.0.provider))
        .unwrap_or_else(|| OIDC_PROVIDER.to_owned());
    match bakasync_auth::oidc_complete::unlink(&state.accounts, &session, &provider).await {
        Ok(()) => (StatusCode::OK, Json(UnlinkResponse { ok: true })).into_response(),
        Err(error) => unlink_error_response(&error),
    }
}
