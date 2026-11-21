//! OIDC link/unlink for logged-in users (`PLAN.md` §2.2, §2.8): `GET`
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

use crate::auth::caller;
use crate::auth::oidc_identity::{OIDC_IDENTITY_MEMBER, OIDC_PROVIDER};
use crate::auth::oidc_link::{LinkOutcome, UnlinkOutcome, save_link_for};
use crate::auth::sessions::session_user;
use bakasync_store::{AccountRepo, IdentityRepo};

use super::oidc_routes::{OidcResponse, OidcState, begin_authorize, err, oidc_missing};
use crate::routes::rest::schema::auth::AuthUser;
use crate::routes::rest::schema::oidc_link::ProviderSelect;

/// Backend failure body (fail-closed, shared by the link handlers).
fn internal_error() -> OidcResponse {
    err(
        StatusCode::INTERNAL_SERVER_ERROR,
        "internal_error",
        "authentication backend unavailable",
    )
}

/// Missing-or-dead session body (matches the local auth endpoints).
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

/// Finish a link callback for `link_uid`: attach the verified `sub` (never
/// create an account or change username/role; the session already belongs
/// to `link_uid`).
pub async fn link_callback<S>(
    state: &OidcState<S>,
    session: &Session,
    link_uid: &str,
    sub: &str,
) -> OidcResponse
where
    S: AccountRepo + IdentityRepo + Clone + Send + Sync + 'static,
{
    // The session must still belong to the link target: a mid-flow logout
    // must not attach the identity to a stale uid.
    if session_user(session).await.as_deref() != Some(link_uid) {
        return err(
            StatusCode::UNAUTHORIZED,
            "session_changed",
            "session changed during linking; start again",
        );
    }
    let account = match state.accounts.find_by_uid(link_uid).await {
        Err(_) => return internal_error(),
        Ok(None) => return unauthenticated(),
        Ok(Some(row)) => row,
    };
    if account.disabled {
        return err(
            StatusCode::FORBIDDEN,
            "account_disabled",
            "account is disabled",
        );
    }
    match state
        .accounts
        .link_identity(OIDC_PROVIDER, sub, link_uid)
        .await
    {
        Err(_) => internal_error(),
        Ok(LinkOutcome::Conflict) => err(
            StatusCode::CONFLICT,
            "identity_already_linked",
            "this identity is already linked to another account",
        ),
        Ok(LinkOutcome::Linked | LinkOutcome::AlreadyLinked) => (
            StatusCode::OK,
            Json(AuthUser {
                uid: account.uid,
                username: account.username,
                site_role: account.site_role,
            }),
        )
            .into_response(),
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
    let account = match caller::session_account(&state.accounts, &session).await {
        Err(_) => return internal_error().into_response(),
        Ok(None) => return unauthenticated().into_response(),
        Ok(Some(row)) => row,
    };
    if save_link_for(&session, &account.uid).await.is_err() {
        return internal_error().into_response();
    }
    begin_authorize(&state.config, &session).await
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
    if provider != OIDC_PROVIDER {
        return err(
            StatusCode::NOT_FOUND,
            "unknown_provider",
            "no such identity provider",
        );
    }
    let account = match caller::session_account(&state.accounts, &session).await {
        Err(_) => return internal_error(),
        Ok(None) => return unauthenticated(),
        Ok(Some(row)) => row,
    };
    let identities = match state.accounts.list_identities(&account.uid).await {
        Err(_) => return internal_error(),
        Ok(members) => members,
    };
    let has_oidc = identities
        .iter()
        .any(|member| member == OIDC_IDENTITY_MEMBER);
    if !has_oidc {
        return err(
            StatusCode::NOT_FOUND,
            "identity_not_linked",
            "no linked identity for this provider",
        );
    }
    let other_method_remains =
        !account.password_hash.is_empty() || identities.iter().any(|m| m != OIDC_IDENTITY_MEMBER);
    if !other_method_remains {
        return err(
            StatusCode::BAD_REQUEST,
            "last_login_method",
            "add a password before unlinking the last login method",
        );
    }
    match state
        .accounts
        .unlink_identity(&provider, &account.uid)
        .await
    {
        Err(_) => internal_error(),
        Ok(UnlinkOutcome::NoLink) => err(
            StatusCode::NOT_FOUND,
            "identity_not_linked",
            "no linked identity for this provider",
        ),
        Ok(UnlinkOutcome::Removed) => {
            (StatusCode::OK, Json(UnlinkResponse { ok: true })).into_response()
        }
    }
}
