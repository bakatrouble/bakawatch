//! Session index keys (`PLAN.md` §4 sessions index).
//!
//! Moved from `bakasync::auth::sessions` (SYNC-203 step 2): the
//! `user:{uid}:sessions` key builder is pure string formatting, so storage
//! can own the reference without depending on auth. The session store and
//! cookie setup stay in the monolith; the index TTL constant lives here
//! (SYNC-205 step 4) because both the store crate (the `PasswordStore`
//! session-index writes) and the monolith (the session store) share it.

/// TTL for the `user:{uid}:sessions` index: the session lifetime plus one
/// day of headroom, refreshed on every session write so a live account's
/// index never expires out from under it.
pub const USER_SESSIONS_TTL_SECS: u64 = 31 * 24 * 3600;

/// `user:{uid}:sessions` — SET of live session ids for one account.
/// Format matches `storage::valkey::keys`; kept here so storage and auth
/// share one builder without a `storage -> auth` edge.
#[must_use]
pub fn user_sessions_key(uid: &str) -> String {
    format!("user:{uid}:sessions")
}
