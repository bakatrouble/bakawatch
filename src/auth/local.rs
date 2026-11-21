//! Local-account credential rules: username validation, password floor,
//! argon2id hashing (`PLAN.md` §2.8).
//!
//! Hashing uses the same primitive and parameters as anonymous room secrets
//! ([`crate::realtime::identity`]): `argon2` crate, argon2id, default
//! parameters. Verification goes through the crate's constant-time verify,
//! never a handrolled comparison.

use argon2::Argon2;
use argon2::password_hash::{PasswordHasher, PasswordVerifier, phc::PasswordHash};
use thiserror::Error;

/// Minimum username length (`PLAN.md` §2.8: 3–32 chars).
pub const USERNAME_MIN_LEN: usize = 3;
/// Maximum username length (`PLAN.md` §2.8: 3–32 chars).
pub const USERNAME_MAX_LEN: usize = 32;
/// Floor for `PASSWORD_MIN_LENGTH` (`PLAN.md` §2.8: default 12, floor 8).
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

/// Check the §2.8 username rules: 3–32 chars, `[a-zA-Z0-9_.-]`.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn username_rule_table() {
        // (input, expected)
        let cases: &[(String, Result<(), UsernameError>)] = &[
            ("ab".to_owned(), Err(UsernameError::TooShort)),
            ("".to_owned(), Err(UsernameError::TooShort)),
            ("abc".to_owned(), Ok(())),
            ("alice_99.-x".to_owned(), Ok(())),
            ("ABC-_.9".to_owned(), Ok(())),
            ("a-b_c.d9".to_owned(), Ok(())),
            ("with space".to_owned(), Err(UsernameError::InvalidChars)),
            ("semi;colon".to_owned(), Err(UsernameError::InvalidChars)),
            ("slash/x".to_owned(), Err(UsernameError::InvalidChars)),
            ("at@x".to_owned(), Err(UsernameError::InvalidChars)),
            ("ünïcode".to_owned(), Err(UsernameError::InvalidChars)),
            ("a".repeat(32), Ok(())),
            ("a".repeat(33), Err(UsernameError::TooLong)),
        ];
        for (input, expected) in cases {
            assert_eq!(&validate_username(input), expected, "input: {input:?}");
        }
    }

    #[test]
    fn password_floor_from_config() {
        assert_eq!(effective_password_min(12), 12);
        assert_eq!(effective_password_min(20), 20);
        assert_eq!(effective_password_min(8), 8);
        assert_eq!(effective_password_min(7), 8, "floor 8 applies");
        assert_eq!(effective_password_min(0), 8, "floor 8 applies");
    }

    #[test]
    fn hash_then_verify_roundtrip() {
        let hash = hash_password("correct horse battery staple").unwrap();
        assert!(hash.starts_with("$argon2id$"));
        assert!(verify_password("correct horse battery staple", &hash));
        assert!(!verify_password("wrong password", &hash));
    }

    #[test]
    fn malformed_hash_verifies_false() {
        assert!(!verify_password("secret", "not-a-phc-string"));
        assert!(!verify_password("secret", ""));
    }
}
