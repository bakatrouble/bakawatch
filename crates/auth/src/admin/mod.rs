//! Admin account management: who may act, the user listing, role and disable
//! changes, session revocation, and the audit trail. The api maps the
//! outcomes to HTTP.

pub mod create;

use tower_sessions::Session;

use bakawatch_schema::account::AccountView;
use bakawatch_schema::audit::AuditAction;
use bakawatch_store::Store;
use bakawatch_store::repos::audit::AuditEntry;
use bakawatch_store::sql::SqlStoreError;

use crate::caller::{login_methods, site_role_from_str};
use crate::session::session_user;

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
    /// Linked OIDC identities with their link times.
    pub identities: Vec<bakawatch_schema::http::AdminIdentityLink>,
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
/// The session's account row, read through the admin repo. Same rule as
/// [`crate::caller::session_account`]: `None` for anonymous or disabled.
async fn admin_session_account(
    store: &Store,
    session: &Session,
) -> Result<Option<AccountView>, SqlStoreError> {
    let Some(uid) = session_user(session).await else {
        return Ok(None);
    };
    let account = store.admin.find_by_uid(&uid).await?;
    Ok(account.filter(|row| !row.disabled))
}

/// The acting admin's account id, when the session is an admin.
///
/// # Errors
/// [`AccessError`] for a missing session, a non-admin, or a backend failure.
pub async fn admin_actor(store: &Store, session: &Session) -> Result<String, AccessError> {
    let account = admin_session_account(store, session)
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
pub async fn list_users(
    store: &Store,
    limit: u64,
    offset: u64,
) -> Result<Vec<UserView>, UpdateError> {
    let rows = store
        .admin
        .list_accounts()
        .await
        .map_err(|_| UpdateError::Internal)?;
    let offset = usize::try_from(offset).map_or(rows.len(), |offset| offset.min(rows.len()));
    let limit = usize::try_from(limit).unwrap_or(usize::MAX);
    let end = offset.saturating_add(limit).min(rows.len());
    let mut out = Vec::with_capacity(end.saturating_sub(offset));
    for account in &rows[offset..end] {
        out.push(user_view(store, account).await?);
    }
    Ok(out)
}

/// Apply `change` to the account `uid` as `actor`, audit it, revoke sessions
/// when an account is disabled, and return the account as it now reads.
///
/// # Errors
/// [`UpdateError`] for the refusal or failure the api maps to a status.
pub async fn update_user(
    store: &Store,
    actor: &str,
    uid: &str,
    change: &UserChange,
) -> Result<UserView, UpdateError> {
    validate_role_change(change)?;
    let target = load_account(store, uid).await?;
    if is_self_action(actor, &target, change) {
        return Err(UpdateError::SelfAction);
    }
    if let Some(role) = change.site_role.as_deref() {
        apply_site_role(store, actor, &target, role).await?;
    }
    if let Some(disabled) = change.disabled {
        apply_disabled(store, actor, &target, disabled).await?;
    }
    let updated = reload_account(store, &target).await?;
    user_view(store, &updated).await
}

/// Reject a site role the system does not know.
fn validate_role_change(change: &UserChange) -> Result<(), UpdateError> {
    match change.site_role.as_deref() {
        None | Some("user" | "admin") => Ok(()),
        Some(_) => Err(UpdateError::InvalidSiteRole),
    }
}

/// Whether the change would disable or demote the acting admin themselves.
fn is_self_action(actor: &str, target: &AccountView, change: &UserChange) -> bool {
    target.uid == actor
        && (change.site_role.as_deref() == Some("user") || change.disabled == Some(true))
}

async fn load_account(store: &Store, uid: &str) -> Result<AccountView, UpdateError> {
    match store.admin.find_by_uid(uid).await {
        Err(_) => Err(UpdateError::Internal),
        Ok(Some(row)) => Ok(row),
        Ok(None) => Err(UpdateError::NotFound),
    }
}

async fn reload_account(store: &Store, target: &AccountView) -> Result<AccountView, UpdateError> {
    match store.admin.find_by_uid(&target.uid).await {
        Err(_) => Err(UpdateError::Internal),
        Ok(Some(row)) => Ok(row),
        Ok(None) => Ok(target.clone()),
    }
}

async fn apply_site_role(
    store: &Store,
    actor: &str,
    target: &AccountView,
    role: &str,
) -> Result<(), UpdateError> {
    if role == target.site_role {
        return Ok(());
    }
    store
        .admin
        .set_site_role(&target.uid, site_role_from_str(role))
        .await
        .map_err(|_| UpdateError::Internal)?;
    append(store, actor, AuditAction::SetRole, &target.uid).await?;
    tracing::info!(action = "admin.set_role", actor = %bakawatch_telemetry::redact::redact("userId", actor), target = %bakawatch_telemetry::redact::redact("userId", &target.uid), "admin action");
    Ok(())
}

async fn apply_disabled(
    store: &Store,
    actor: &str,
    target: &AccountView,
    disabled: bool,
) -> Result<(), UpdateError> {
    if disabled == target.disabled {
        return Ok(());
    }
    store
        .admin
        .set_disabled(&target.uid, disabled)
        .await
        .map_err(|_| UpdateError::Internal)?;
    let action = if disabled {
        AuditAction::Disable
    } else {
        AuditAction::Enable
    };
    append(store, actor, action, &target.uid).await?;
    if disabled {
        revoke_all_sessions(store, &target.uid).await?;
    }
    tracing::info!(action = action.as_str(), actor = %bakawatch_telemetry::redact::redact("userId", actor), target = %bakawatch_telemetry::redact::redact("userId", &target.uid), "admin action");
    Ok(())
}

async fn user_view(store: &Store, account: &AccountView) -> Result<UserView, UpdateError> {
    let links = store
        .admin
        .load_identity_links(&account.uid)
        .await
        .map_err(|_| UpdateError::Internal)?;
    let providers: Vec<String> = links.iter().map(|link| link.provider.clone()).collect();
    Ok(UserView {
        id: account.uid.clone(),
        username: account.username.clone(),
        site_role: account.site_role.clone(),
        disabled: account.disabled,
        login_methods: login_methods(account, &providers),
        identities: links
            .into_iter()
            .map(|link| bakawatch_schema::http::AdminIdentityLink {
                provider: link.provider,
                linked_at: link.linked_at,
            })
            .collect(),
        created_at: account.created_at.clone(),
    })
}

async fn append(
    store: &Store,
    actor: &str,
    action: AuditAction,
    target: &str,
) -> Result<(), UpdateError> {
    store
        .admin
        .append_audit(&audit_entry(actor, action, target))
        .await
        .map_err(|_| UpdateError::Internal)
}

/// One audit entry for an admin action, stamped now.
#[must_use]
pub fn audit_entry(actor: &str, action: AuditAction, target: &str) -> AuditEntry {
    AuditEntry {
        actor: actor.to_owned(),
        action,
        target: target.to_owned(),
        time_secs: i64::try_from(bakawatch_store::cli_admin::now_secs()).unwrap_or(i64::MAX),
    }
}

/// Revoke every live session of `uid` in one store step (the session
/// records and the per-user index), returning the revoked count.
///
/// # Errors
/// [`UpdateError::Internal`] when the store step fails.
pub async fn revoke_all_sessions(store: &Store, uid: &str) -> Result<(), UpdateError> {
    let revoked = store
        .admin
        .revoke_sessions_fast(uid)
        .await
        .map_err(|_| UpdateError::Internal)?;
    tracing::info!(outcome = "revoked", user = %bakawatch_telemetry::redact::redact("userId", uid), revoked = revoked, "sessions revoked");
    Ok(())
}

/// Whether `session` belongs to a logged-in account (used by callers that
/// need the id only).
pub async fn session_uid(session: &Session) -> Option<String> {
    session_user(session).await
}
