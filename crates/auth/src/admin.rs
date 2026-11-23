//! Admin account management: who may act, the user listing, role and disable
//! changes, session revocation, and the audit trail. The api maps the
//! outcomes to HTTP.

use tower_sessions::{Session, SessionStore, session::Id};

use bakawatch_store::AuditLog;
use bakawatch_store::accounts::{AccountRepo, StoredAccount};
use bakawatch_store::admin::{AdminBackend, AdminSessions};

use crate::caller::login_methods;
use crate::sessions::session_user;

/// Why the session may not act as an admin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccessError {
    /// No logged-in account.
    Unauthenticated,
    /// The account is not an admin.
    Forbidden,
    /// The account backend failed.
    Internal,
}

/// One account as the admin listing shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserView {
    /// Account id.
    pub id: String,
    /// Login name.
    pub username: String,
    /// `user` or `admin`.
    pub site_role: String,
    /// Whether the account is disabled.
    pub disabled: bool,
    /// Login methods: `local`, `oidc`, or both.
    pub login_methods: Vec<String>,
    /// Creation stamp, as stored.
    pub created_at: String,
}

/// A requested change to one account. Absent fields stay unchanged.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UserChange {
    /// New site role (`user` or `admin`).
    pub site_role: Option<String>,
    /// New disabled flag.
    pub disabled: Option<bool>,
}

/// Why an account change was refused or failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateError {
    /// The requested site role is not `user` or `admin`.
    InvalidSiteRole,
    /// No such account.
    NotFound,
    /// An admin may not disable or demote themselves.
    SelfAction,
    /// A backend failure.
    Internal,
}

/// The acting admin's account id, when the session is an admin.
///
/// # Errors
/// [`AccessError`] for a missing session, a non-admin, or a backend failure.
pub async fn admin_actor<A: AdminBackend + AccountRepo>(
    backend: &A,
    session: &Session,
) -> Result<String, AccessError> {
    let account = crate::caller::session_account(backend, session)
        .await
        .map_err(|_| AccessError::Internal)?;
    match account {
        None => Err(AccessError::Unauthenticated),
        Some(row) if row.site_role == "admin" => Ok(row.uid),
        Some(_) => Err(AccessError::Forbidden),
    }
}

/// One page of the account listing, newest-first as the store returns them.
///
/// # Errors
/// [`UpdateError::Internal`] on a backend failure.
pub async fn list_users<A>(
    backend: &A,
    limit: u64,
    offset: u64,
) -> Result<Vec<UserView>, UpdateError>
where
    A: AdminBackend + AccountRepo,
{
    let rows = backend
        .list_accounts()
        .await
        .map_err(|_| UpdateError::Internal)?;
    let offset = usize::try_from(offset).map_or(rows.len(), |offset| offset.min(rows.len()));
    let limit = usize::try_from(limit).unwrap_or(usize::MAX);
    let end = offset.saturating_add(limit).min(rows.len());
    let mut out = Vec::with_capacity(end.saturating_sub(offset));
    for account in &rows[offset..end] {
        out.push(user_view(backend, account).await?);
    }
    Ok(out)
}

/// Apply `change` to the account `uid` as `actor`, audit it, revoke sessions
/// when an account is disabled, and return the account as it now reads.
///
/// # Errors
/// [`UpdateError`] for the refusal or failure the api maps to a status.
pub async fn update_user<A, T>(
    backend: &A,
    sessions: &T,
    actor: &str,
    uid: &str,
    change: &UserChange,
) -> Result<UserView, UpdateError>
where
    A: AdminBackend + AccountRepo + AuditLog + AdminSessions,
    T: SessionStore,
{
    if let Some(role) = change.site_role.as_deref()
        && role != "user"
        && role != "admin"
    {
        return Err(UpdateError::InvalidSiteRole);
    }
    let target = match backend.load_account(uid).await {
        Err(_) => return Err(UpdateError::Internal),
        Ok(Some(row)) => row,
        Ok(None) => return Err(UpdateError::NotFound),
    };
    if target.uid == actor
        && (change.site_role.as_deref() == Some("user") || change.disabled == Some(true))
    {
        return Err(UpdateError::SelfAction);
    }
    if let Some(role) = change.site_role.as_deref()
        && role != target.site_role
    {
        backend
            .set_site_role(&target.uid, role)
            .await
            .map_err(|_| UpdateError::Internal)?;
        append(backend, actor, "admin.set_role", &target.uid).await?;
        tracing::info!(action = "admin.set_role", actor = %bakawatch_telemetry::redact::redact("userId", actor), target = %bakawatch_telemetry::redact::redact("userId", &target.uid), "admin action");
    }
    if let Some(disabled) = change.disabled
        && disabled != target.disabled
    {
        AdminBackend::set_disabled(backend, &target.uid, disabled)
            .await
            .map_err(|_| UpdateError::Internal)?;
        let action = if disabled {
            "admin.disable"
        } else {
            "admin.enable"
        };
        append(backend, actor, action, &target.uid).await?;
        if disabled {
            revoke_all_sessions(backend, sessions, &target.uid).await?;
        }
        tracing::info!(action = action, actor = %bakawatch_telemetry::redact::redact("userId", actor), target = %bakawatch_telemetry::redact::redact("userId", &target.uid), "admin action");
    }
    let updated = match backend.load_account(&target.uid).await {
        Err(_) => return Err(UpdateError::Internal),
        Ok(Some(row)) => row,
        Ok(None) => target,
    };
    user_view(backend, &updated).await
}

async fn user_view<A: AdminBackend>(
    backend: &A,
    account: &StoredAccount,
) -> Result<UserView, UpdateError> {
    let identities = backend
        .load_identities(&account.uid)
        .await
        .map_err(|_| UpdateError::Internal)?;
    Ok(UserView {
        id: account.uid.clone(),
        username: account.username.clone(),
        site_role: account.site_role.clone(),
        disabled: account.disabled,
        login_methods: login_methods(account, &identities),
        created_at: account.created_at.clone(),
    })
}

async fn append<A: AuditLog>(
    backend: &A,
    actor: &str,
    action: &str,
    target: &str,
) -> Result<(), UpdateError> {
    backend
        .append_audit(&audit_entry(actor, action, target))
        .await
        .map_err(|_| UpdateError::Internal)
}

/// One audit-trail line for an admin action.
#[must_use]
pub fn audit_entry(actor: &str, action: &str, target: &str) -> String {
    serde_json::json!({
        "actor": actor,
        "action": action,
        "target": target,
        "time": bakawatch_store::cli_admin::now_secs(),
    })
    .to_string()
}

/// Revoke every live session of `uid`: the store's fast path when it has one,
/// else each session id through the session store.
///
/// # Errors
/// [`UpdateError::Internal`] when a store or session step fails.
pub async fn revoke_all_sessions<A: AdminSessions, T: SessionStore>(
    backend: &A,
    sessions: &T,
    uid: &str,
) -> Result<(), UpdateError> {
    if let Some(revoked) = backend
        .revoke_sessions_fast(uid)
        .await
        .map_err(|_| UpdateError::Internal)?
    {
        tracing::info!(outcome = "revoked", user = %bakawatch_telemetry::redact::redact("userId", uid), revoked = revoked, "sessions revoked");
        return Ok(());
    }
    let live = backend
        .live_session_ids(uid)
        .await
        .map_err(|_| UpdateError::Internal)?;
    let mut revoked: u64 = 0;
    for sid in live {
        if let Ok(id) = sid.parse::<Id>()
            && sessions.delete(&id).await.is_err()
        {
            return Err(UpdateError::Internal);
        }
        backend
            .forget_session(uid, &sid)
            .await
            .map_err(|_| UpdateError::Internal)?;
        revoked = revoked.saturating_add(1);
    }
    tracing::info!(outcome = "revoked", user = %bakawatch_telemetry::redact::redact("userId", uid), revoked = revoked, "sessions revoked");
    Ok(())
}

/// Whether `session` belongs to a logged-in account (used by callers that
/// need the id only).
pub async fn session_uid(session: &Session) -> Option<String> {
    session_user(session).await
}
