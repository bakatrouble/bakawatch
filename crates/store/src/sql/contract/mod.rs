//! Shared repository contract: one behaviour suite every SQL backend runs.
//!
//! [`run_storage_contract`] exercises accounts, identities, rooms, and the
//! audit log through the store's own methods, so SQLite and Postgres prove
//! the same behaviour. Failures return a `String` naming the check; tests
//! assert on `Ok`. The per-area checks are `SqlStore` methods in `checks` and
//! `rename`, split out to keep every file under the 400-line cap.
//!
//! The suite is compiled only for tests or the `test-helpers` feature, so its
//! methods never reach a release build.

mod checks;
mod rename;

use crate::sql::SqlStore;

/// Prefix a failure with the check's name.
pub(super) fn fail(check: &str, detail: impl std::fmt::Display) -> String {
    format!("contract {check}: {detail}")
}

/// Run the full behaviour suite against `repo`: create / duplicate
/// (case-insensitive) / find / disable, password read+write, identity
/// link/unlink with owner lists, room register/find/owner-lists/remove,
/// sweep lookup, audit append+page, renames, and the concurrent claim+rename
/// burst. Only the store's methods are used, never backend types.
pub async fn run_storage_contract(repo: &SqlStore) -> Result<(), String> {
    let uid = repo.check_accounts().await?;
    repo.check_disable(&uid).await?;
    repo.check_password(&uid).await?;
    let other = repo.check_identities(&uid).await?;
    repo.check_rooms(&uid, &other).await?;
    repo.check_sweep(&uid).await?;
    repo.check_room_rename(&uid, &other).await?;
    repo.check_remove(&uid).await?;
    repo.check_audit().await?;
    run_concurrent_renames(repo, "conc").await?;
    Ok(())
}

/// Concurrent claims and renames on one store (`check_concurrent_renames`).
/// Also part of [`run_storage_contract`]; exposed so a test can run it alone.
pub async fn run_concurrent_renames(repo: &SqlStore, tag: &str) -> Result<(), String> {
    repo.check_concurrent_renames(tag, 16).await
}
