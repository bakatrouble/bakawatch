//! Session index TTL (`PLAN.md` §4 sessions index).
//!
//! Moved from `bakasync::auth::sessions` (SYNC-203 step 2): the TTL constant
//! lives here because both the store crate (the `PasswordStore`
//! session-index writes) and the monolith (the session store) share it.
//! The `user:{uid}:sessions` key builder itself is storage-owned state and
//! lives in [`bakasync_store::valkey::keys::user_sessions`].

/// TTL for the `user:{uid}:sessions` index: the session lifetime plus one
/// day of headroom, refreshed on every session write so a live account's
/// index never expires out from under it.
pub const USER_SESSIONS_TTL_SECS: u64 = 31 * 24 * 3600;
