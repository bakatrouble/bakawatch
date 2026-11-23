//! Login-throttle types and constants: the snapshot and the window/cap
//! values. The counters live in Valkey ([`crate::valkey::Store`]); the
//! throttle policy (evaluation, key builders, check/record helpers) lives in
//! `bakawatch-api` (`login_throttle`).

/// Window for `auth:fail:ip:{ip}` / `auth:fail:user:{name}` counters.
pub const LOGIN_FAIL_WINDOW_SECS: u64 = 900;
/// Failed attempts per IP per window before login is denied.
pub const LOGIN_MAX_FAILS_PER_IP: u64 = 10;
/// Failed attempts per username per window before login is denied.
pub const LOGIN_MAX_FAILS_PER_USER: u64 = 5;

/// One-shot login-throttle read: both failure counters plus their TTLs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThrottleSnapshot {
    /// `auth:fail:ip:{ip}` count; missing or expired keys read as zero.
    pub ip_fails: u64,
    /// `auth:fail:user:{name}` count; missing or expired keys read as zero.
    pub user_fails: u64,
    /// Remaining TTL of the IP counter; `None` when absent or TTL-less.
    pub ip_ttl: Option<i64>,
    /// Remaining TTL of the user counter; `None` when absent or TTL-less.
    pub user_ttl: Option<i64>,
}

/// The `auth:fail:*` keys for one login attempt. The username is lowercased
/// so throttling stays case-insensitive.
#[must_use]
pub fn login_throttle_keys(client_ip: &str, username: &str) -> (String, String) {
    (
        crate::valkey::keys::auth_fail_ip(client_ip),
        crate::valkey::keys::auth_fail_user(&username.to_lowercase()),
    )
}
