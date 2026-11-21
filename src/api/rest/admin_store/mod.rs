//! Admin backend seam: [`AdminBackend`] plus the audit entry builder and
//! session revocation (`PLAN.md` §2.10, §4).
//!
//! Moved to `bakasync-store` (SYNC-205 step 4): the [`AdminBackend`] trait
//! and its Valkey/SQL implementations live in
//! [`bakasync_store::admin`]; this module re-exports the trait so existing
//! `crate::api::rest::admin_store::*` paths keep working. The audit entry
//! builder and session revocation stay here — they are route-layer policy
//! over the trait.
//!
//! The audit append delegates to the A06 writer
//! ([`AdminStore`](crate::cli::admin::AdminStore)), not a second one, and
//! revocation deletes through the `user:{uid}:sessions` index shared with
//! the A05 password change.
use tower_sessions::{SessionStore, session::Id};

use super::admin::internal_error;

pub use bakasync_store::admin::{AdminBackend, REVOKE_SESSIONS_SCRIPT};

/// One `audit:admin` JSON entry: the acting admin id, the action, the target
/// uid, and the time (`PLAN.md` §4, same shape as the A06 entries).
#[must_use]
pub fn audit_entry(actor: &str, action: &str, target: &str) -> String {
    serde_json::json!({
        "actor": actor,
        "action": action,
        "target": target,
        "time": crate::cli::admin::now_secs(),
    })
    .to_string()
}

/// Delete every live session record of `uid` and drop the index members.
/// Fast backends ([`AdminBackend::revoke_sessions_fast`]) do it in one
/// round trip; the rest loop: delete each record through `sessions`, then
/// forget it. Unparseable members are index litter: dropped from the set
/// even though no record can be deleted for them.
pub async fn revoke_all_sessions<A: AdminBackend, T: SessionStore>(
    backend: &A,
    sessions: &T,
    uid: &str,
) -> Result<(), Box<axum::response::Response>> {
    if let Some(revoked) = backend
        .revoke_sessions_fast(uid)
        .await
        .map_err(|_| Box::new(internal_error()))?
    {
        tracing::info!(outcome = "revoked", user = %crate::telemetry::redact("userId", uid), revoked = revoked, "sessions revoked");
        return Ok(());
    }
    let live = backend
        .live_session_ids(uid)
        .await
        .map_err(|_| Box::new(internal_error()))?;
    let mut revoked: u64 = 0;
    for sid in live {
        if let Ok(id) = sid.parse::<Id>()
            && sessions.delete(&id).await.is_err()
        {
            return Err(Box::new(internal_error()));
        }
        backend
            .forget_session(uid, &sid)
            .await
            .map_err(|_| Box::new(internal_error()))?;
        revoked = revoked.saturating_add(1);
    }
    tracing::info!(outcome = "revoked", user = %crate::telemetry::redact("userId", uid), revoked = revoked, "sessions revoked");
    Ok(())
}

#[cfg(test)]
mod tests;
