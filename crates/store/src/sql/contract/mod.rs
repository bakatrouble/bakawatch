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

impl SqlStore {
    /// Run the full behaviour suite against `repo`: create / duplicate
    /// (case-insensitive) / find / disable, password read+write, identity
    /// link/unlink with owner lists, room register/find/owner-lists/remove,
    /// sweep lookup, audit append+page, renames, and the concurrent claim+rename
    /// burst. Only the store's methods are used, never backend types.
    pub async fn run_storage_contract(&self) -> Result<(), String> {
        let uid = self.check_accounts().await?;
        self.check_disable(&uid).await?;
        self.check_password(&uid).await?;
        let other = self.check_identities(&uid).await?;
        self.check_rooms(&uid, &other).await?;
        self.check_sweep(&uid).await?;
        self.check_room_rename(&uid, &other).await?;
        self.check_remove(&uid).await?;
        self.check_audit().await?;
        self.run_concurrent_renames("conc").await?;
        Ok(())
    }
}

impl SqlStore {
    /// Concurrent claims and renames on one store (`check_concurrent_renames`).
    /// Also part of [`run_storage_contract`]; exposed so a test can run it alone.
    pub async fn run_concurrent_renames(&self, tag: &str) -> Result<(), String> {
        self.check_concurrent_renames(tag, 16).await
    }
}
