//! OIDC link/unlink for logged-in users (`PLAN.md` §2.2, §2.8): `GET`
//! starts the PKCE flow with the uid recorded as `link_for_uid`; `DELETE`
//! drops the identity row unless it is the last login method (`400`).

use axum::{
    Json,
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::json;
use tower_sessions::{Session, session::Error as SessionError};

use super::caller;
use super::oidc_identity::{OIDC_IDENTITY_MEMBER, OIDC_PROVIDER, OidcStore};
use super::oidc_routes::{OidcResponse, OidcState, begin_authorize, err, oidc_missing};
use super::routes::AuthUser;
use super::sessions::session_user;
use crate::store::{Store, keys};

/// Session key for the pending link target. Consumed one-time by the
/// callback, so a stale marker can never turn a later login into a link.
const SESSION_LINK_FOR_KEY: &str = "oidc_link_for";

/// Record `uid` as the link target for the pending PKCE flow.
pub async fn save_link_for(session: &Session, uid: &str) -> Result<(), SessionError> {
    session.insert(SESSION_LINK_FOR_KEY, uid).await
}

/// Take the link target out of the session (key removed either way).
pub async fn take_link_for(session: &Session) -> Option<String> {
    let uid: Option<String> = session.get(SESSION_LINK_FOR_KEY).await.ok()?;
    let _ = session.remove::<String>(SESSION_LINK_FOR_KEY).await;
    uid
}

/// Outcome of [`OidcLinkStore::link_identity`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkOutcome {
    Linked,
    AlreadyLinked,
    Conflict,
}

/// Outcome of [`OidcLinkStore::unlink_identity`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnlinkOutcome {
    Removed,
    NoLink,
}

/// Valkey backend for OIDC link/unlink, implemented for [`Store`] (atomic
/// Lua) and for [`FakeAccountStore`](super::accounts::FakeAccountStore).
pub trait OidcLinkStore: OidcStore {
    /// Attach `(provider, sub)` to `uid` (`Conflict` when taken by another uid).
    fn link_identity(
        &self,
        provider: &str,
        sub: &str,
        uid: &str,
    ) -> impl std::future::Future<Output = Result<LinkOutcome, Self::Error>> + Send;
    /// Remove the `(provider, *)` identity row pointing at `uid` (via the `user:{uid}:oidc` index).
    fn unlink_identity(
        &self,
        provider: &str,
        uid: &str,
    ) -> impl std::future::Future<Output = Result<UnlinkOutcome, Self::Error>> + Send;
}

impl OidcLinkStore for Store {
    async fn link_identity(
        &self,
        provider: &str,
        sub: &str,
        uid: &str,
    ) -> Result<LinkOutcome, Self::Error> {
        const LINK_IDENTITY_SCRIPT: &str = r#"local existing = redis.call("GET", KEYS[2])
if existing then
  if existing == ARGV[2] then return 0 end
  return -1
end
redis.call("SET", KEYS[2], ARGV[2])
redis.call("SADD", KEYS[1], ARGV[1])
redis.call("SADD", KEYS[3], KEYS[2])
return 1"#;
        let identities_key = keys::user_identities(uid);
        let identity_key = keys::user_identity(provider, sub);
        let oidc_index_key = keys::user_oidc_index(uid);
        let n: i64 = self
            .eval(
                LINK_IDENTITY_SCRIPT,
                &[
                    identities_key.as_str(),
                    identity_key.as_str(),
                    oidc_index_key.as_str(),
                ],
                &[OIDC_IDENTITY_MEMBER, uid],
            )
            .await?;
        Ok(match n {
            1 => LinkOutcome::Linked,
            0 => LinkOutcome::AlreadyLinked,
            _ => LinkOutcome::Conflict,
        })
    }

    async fn unlink_identity(
        &self,
        provider: &str,
        uid: &str,
    ) -> Result<UnlinkOutcome, Self::Error> {
        // Index-driven unlink over the caller's own `user:{uid}:oidc` set (owner re-checked before DEL).
        const UNLINK_IDENTITY_SCRIPT: &str = r#"local members = redis.call("SMEMBERS", KEYS[1])
for _, m in ipairs(members) do
  if string.sub(m, 1, string.len(ARGV[3])) == ARGV[3] then
    if redis.call("GET", m) == ARGV[2] then
      redis.call("DEL", m)
      redis.call("SREM", KEYS[1], m)
      redis.call("SREM", KEYS[2], ARGV[1])
      return 1
    end
  end
end
return 0"#;
        let oidc_index_key = keys::user_oidc_index(uid);
        let identities_key = keys::user_identities(uid);
        let prefix = format!("user:identity:{provider}:");
        let n: i64 = self
            .eval(
                UNLINK_IDENTITY_SCRIPT,
                &[oidc_index_key.as_str(), identities_key.as_str()],
                &[OIDC_IDENTITY_MEMBER, uid, prefix.as_str()],
            )
            .await?;
        Ok(if n == 1 {
            UnlinkOutcome::Removed
        } else {
            UnlinkOutcome::NoLink
        })
    }
}

/// In-memory [`OidcLinkStore`] for [`FakeAccountStore`](super::accounts::FakeAccountStore).
impl OidcLinkStore for super::accounts::FakeAccountStore {
    async fn link_identity(
        &self,
        provider: &str,
        sub: &str,
        uid: &str,
    ) -> Result<LinkOutcome, Self::Error> {
        let mut guard = self.inner.lock().unwrap();
        let key = keys::user_identity(provider, sub);
        match guard.identities.get(&key) {
            Some(existing) if existing == uid => Ok(LinkOutcome::AlreadyLinked),
            Some(_) => Ok(LinkOutcome::Conflict),
            None => {
                guard.identities.insert(key.clone(), uid.to_owned());
                guard
                    .user_identities
                    .entry(uid.to_owned())
                    .or_default()
                    .insert(OIDC_IDENTITY_MEMBER.to_owned());
                guard
                    .oidc_index
                    .entry(uid.to_owned())
                    .or_default()
                    .insert(key);
                Ok(LinkOutcome::Linked)
            }
        }
    }

    async fn unlink_identity(
        &self,
        provider: &str,
        uid: &str,
    ) -> Result<UnlinkOutcome, Self::Error> {
        let mut guard = self.inner.lock().unwrap();
        let prefix = format!("user:identity:{provider}:");
        let hit = guard
            .identities
            .iter()
            .find(|(key, owner)| key.starts_with(&prefix) && owner.as_str() == uid)
            .map(|(key, _)| key.clone());
        match hit {
            None => Ok(UnlinkOutcome::NoLink),
            Some(key) => {
                guard.identities.remove(&key);
                if let Some(set) = guard.user_identities.get_mut(uid) {
                    set.remove(OIDC_IDENTITY_MEMBER);
                }
                if let Some(index) = guard.oidc_index.get_mut(uid) {
                    index.remove(&key);
                }
                Ok(UnlinkOutcome::Removed)
            }
        }
    }
}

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
    S: OidcLinkStore + Clone + Send + Sync + 'static,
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
    let account = match state.accounts.load_account(link_uid).await {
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
            HeaderMap::new(),
            Json(json!(AuthUser {
                uid: account.uid,
                username: account.username,
                site_role: account.site_role,
            })),
        ),
    }
}

/// `GET /api/auth/oidc/link`: requires a session. Records the session
/// user as the link target, then starts the same PKCE redirect as login.
#[utoipa::path(
    get,
    path = "/api/auth/oidc/link",
    operation_id = "oidc_link",
    responses(
        (status = 302, description = "Redirect to the identity provider"),
        (status = 401, description = "No session", body = serde_json::Value),
        (status = 404, description = "OIDC login is not configured", body = serde_json::Value),
        (status = 500, description = "Session unwritable", body = serde_json::Value),
        (status = 502, description = "Identity provider unreachable", body = serde_json::Value)
    )
)]
pub async fn link<S>(State(state): State<OidcState<S>>, session: Session) -> Response
where
    S: OidcLinkStore + Clone + Send + Sync + 'static,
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

/// Provider selector for `DELETE /api/auth/oidc/link`: `?provider=` or a
/// `{"provider": ...}` JSON body. Defaults to `oidc`.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct ProviderSelect {
    pub provider: Option<String>,
}

/// `DELETE /api/auth/oidc/link`: requires a session. `400` when the unlink
/// would leave no login method, `404` when nothing is linked.
#[utoipa::path(
    delete,
    path = "/api/auth/oidc/link",
    operation_id = "oidc_unlink",
    params(("provider" = Option<String>, Query, description = "Identity provider; defaults to oidc")),
    request_body = ProviderSelect,
    responses(
        (status = 200, description = "Identity unlinked", body = serde_json::Value),
        (status = 400, description = "Last login method, or unknown provider", body = serde_json::Value),
        (status = 401, description = "No session", body = serde_json::Value),
        (status = 404, description = "Nothing linked, or OIDC disabled", body = serde_json::Value),
        (status = 500, description = "Authentication backend unavailable", body = serde_json::Value)
    )
)]
pub async fn unlink<S>(
    State(state): State<OidcState<S>>,
    session: Session,
    Query(query): Query<ProviderSelect>,
    body: Option<Json<ProviderSelect>>,
) -> OidcResponse
where
    S: OidcLinkStore + Clone + Send + Sync + 'static,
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
    let identities = match state.accounts.load_identities(&account.uid).await {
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
        Ok(UnlinkOutcome::Removed) => (
            StatusCode::OK,
            HeaderMap::new(),
            Json(json!({ "ok": true })),
        ),
    }
}
