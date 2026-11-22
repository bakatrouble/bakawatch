//! Shared repository contract: one behaviour suite every SQL backend runs.
//!
//! [`run_storage_contract`] exercises accounts, identities, rooms, and the
//! audit log through the repository traits only, so SQLite and Postgres
//! prove the same behaviour. Failures return a `String` naming the check;
//! tests assert on `Ok`. The per-area checks live in
//! [`super::contract_checks`] to keep both files under the 400-line cap.

use super::contract_checks::{
    check_accounts, check_audit, check_identities, check_remove, check_rooms, check_sweep,
};
use super::{AuditLog, IdentityRepo, RoomRegistry};
use bakasync_domain::accounts::AccountRepo;

pub(super) fn fail(check: &str, detail: impl std::fmt::Display) -> String {
    format!("contract {check}: {detail}")
}

/// Disable flag round-trip.
async fn check_disable<R>(repo: &R, uid: &str) -> Result<(), String>
where
    R: AccountRepo,
    <R as AccountRepo>::Error: std::fmt::Debug,
{
    repo.set_disabled(uid, true)
        .await
        .map_err(|e| fail("disable", format!("{e:?}")))?;
    let disabled = repo
        .find_by_uid(uid)
        .await
        .map_err(|e| fail("disable", format!("{e:?}")))?
        .ok_or_else(|| fail("disable", "row missing"))?;
    if !disabled.disabled {
        return Err(fail("disable", "flag not set"));
    }
    repo.set_disabled(uid, false)
        .await
        .map_err(|e| fail("reenable", format!("{e:?}")))?;
    Ok(())
}

/// Password hash read and write.
async fn check_password<R>(repo: &R, uid: &str) -> Result<(), String>
where
    R: AccountRepo,
    <R as AccountRepo>::Error: std::fmt::Debug,
{
    let hash = repo
        .password_hash(uid)
        .await
        .map_err(|e| fail("password_read", format!("{e:?}")))?
        .ok_or_else(|| fail("password_read", "row missing"))?;
    if hash != "hash-1" {
        return Err(fail("password_read", "unexpected hash"));
    }
    repo.set_password_hash(uid, "hash-2")
        .await
        .map_err(|e| fail("password_write", format!("{e:?}")))?;
    let hash = repo
        .password_hash(uid)
        .await
        .map_err(|e| fail("password_write", format!("{e:?}")))?
        .ok_or_else(|| fail("password_write", "row missing"))?;
    if hash != "hash-2" {
        return Err(fail("password_write", "hash not stored"));
    }
    if repo
        .password_hash("no-such-uid")
        .await
        .map_err(|e| fail("password_missing", format!("{e:?}")))?
        .is_some()
    {
        return Err(fail("password_missing", "unknown uid must miss"));
    }
    Ok(())
}

/// Run the full behaviour suite against `repo`: create / duplicate
/// (case-insensitive) / find / disable, password read+write, identity
/// link/unlink with owner lists, room register/find/owner-lists/remove,
/// sweep lookup, and audit append+page. Repository-agnostic: only the
/// traits are used, never backend types.
pub async fn run_storage_contract<R>(repo: &R) -> Result<(), String>
where
    R: AccountRepo + IdentityRepo + RoomRegistry + AuditLog,
    <R as AccountRepo>::Error: std::fmt::Debug,
    <R as IdentityRepo>::Error: std::fmt::Debug,
    <R as RoomRegistry>::Error: std::fmt::Debug,
    <R as AuditLog>::Error: std::fmt::Debug,
{
    let uid = check_accounts(repo).await?;
    check_disable(repo, &uid).await?;
    check_password(repo, &uid).await?;
    let other = check_identities(repo, &uid).await?;
    check_rooms(repo, &uid, &other).await?;
    check_sweep(repo, &uid).await?;

    // --- Rename: move to a new slug, mark permanent. ---
    super::contract_rename::check_room_rename(repo, &uid, &other).await?;
    check_remove(repo, &uid).await?;
    check_audit(repo).await?;
    Ok(())
}
