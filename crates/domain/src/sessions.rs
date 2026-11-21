//! Session index keys (`PLAN.md` §4 sessions index).
//!
//! Moved from `bakasync::auth::sessions` (SYNC-203 step 2): the
//! `user:{uid}:sessions` key builder is pure string formatting, so storage
//! can own the reference without depending on auth. The session store,
//! cookie setup, and TTL constants stay in the monolith.

/// `user:{uid}:sessions` — SET of live session ids for one account.
/// Format matches `storage::valkey::keys`; kept here so storage and auth
/// share one builder without a `storage -> auth` edge.
#[must_use]
pub fn user_sessions_key(uid: &str) -> String {
    format!("user:{uid}:sessions")
}
