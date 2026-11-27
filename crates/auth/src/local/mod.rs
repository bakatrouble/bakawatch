//! Local-account credential rules: username validation, password floor,
//! argon2id hashing.
//!
//! Hashing uses the same primitive and parameters as anonymous room secrets
//! ([`crate::realtime::identity`]): `argon2` crate, argon2id, default
//! parameters. Verification goes through the crate's constant-time verify,
//! never a handrolled comparison.

pub mod flow;
pub mod hash_async;

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, PasswordVerifier, phc::PasswordHash};
use thiserror::Error;

use bakawatch_store::repos::identities::{USERNAME_MAX_LEN, USERNAME_MIN_LEN};

/// Floor for `PASSWORD_MIN_LENGTH` (default 12, floor 8).
/// The configured value is raised to this floor, never lowered.
pub const PASSWORD_MIN_LEN_FLOOR: u32 = 8;

/// Why a username was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum UsernameError {
    /// Fewer than [`USERNAME_MIN_LEN`] characters.
    #[error("username must be at least 3 characters")]
    TooShort,
    /// More than [`USERNAME_MAX_LEN`] characters.
    #[error("username must be at most 32 characters")]
    TooLong,
    /// A character outside `[a-zA-Z0-9_.-]`.
    #[error("username may only contain a-z, A-Z, 0-9, '_', '.', '-'")]
    InvalidChars,
}

/// Check the username rules: 3–32 chars, `[a-zA-Z0-9_.-]`.
/// Uniqueness (case-insensitive) is enforced at claim time, not here.
pub fn validate_username(name: &str) -> Result<(), UsernameError> {
    let len = name.chars().count();
    if len < USERNAME_MIN_LEN {
        return Err(UsernameError::TooShort);
    }
    if len > USERNAME_MAX_LEN {
        return Err(UsernameError::TooLong);
    }
    let ok = name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '-');
    if !ok {
        return Err(UsernameError::InvalidChars);
    }
    Ok(())
}

/// Effective password minimum: the configured `PASSWORD_MIN_LENGTH`,
/// raised to the floor of 8 when a smaller value is configured.
#[must_use]
pub fn effective_password_min(configured: u32) -> u32 {
    configured.max(PASSWORD_MIN_LEN_FLOOR)
}

/// Hash a password with argon2id (default parameters) and a fresh random
/// salt. Returns the PHC string (starts with `$argon2id$`). Fails only when
/// the password exceeds argon2's length cap or the allocator is exhausted;
/// callers map the error into their domain type (fail closed).
pub fn hash_password(password: &str) -> Result<String, argon2::password_hash::Error> {
    Argon2::default()
        .hash_password(password.as_bytes())
        .map(|hash| hash.to_string())
}

/// Check a candidate password against a stored PHC hash with the crate's
/// constant-time verify. Returns `false` for a wrong password and for a
/// malformed hash (no error detail leaks to the caller).
#[must_use]
pub fn verify_password(password: &str, hash: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(hash) else {
        return false;
    };
    Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok()
}
