//! Display-name rules for accounts and the presence name built from them.
//!
//! Pure: the trim/clear/length/control-character rules and the presence
//! fallback. The account operations in [`super`] and the socket's session
//! resolver ([`crate::session::accounts`]) call these.

/// Maximum account display-name length in characters.
pub const MAX_ACCOUNT_DISPLAY_NAME_LEN: usize = 64;

/// Errors from account display-name validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountDisplayNameError {
    /// Trimmed name exceeds 64 characters.
    TooLong,
    /// Trimmed name contains control characters.
    InvalidCharacters,
}

/// Validate an account display name: trim, empty clears to `None`, else
/// at most 64 characters with no control characters.
pub fn validate_account_display_name(
    raw: Option<&str>,
) -> Result<Option<String>, AccountDisplayNameError> {
    let trimmed = raw.map(str::trim).filter(|s| !s.is_empty());
    let Some(name) = trimmed else {
        return Ok(None);
    };
    if name.chars().count() > MAX_ACCOUNT_DISPLAY_NAME_LEN {
        return Err(AccountDisplayNameError::TooLong);
    }
    if name.chars().any(char::is_control) {
        return Err(AccountDisplayNameError::InvalidCharacters);
    }
    Ok(Some(name.to_owned()))
}

/// Presence name for an account user: the display name when set (and
/// non-blank), else the username. The header menu and `presence:batch`
/// entries use this; telemetry still only sees the hashed user id.
#[must_use]
pub fn presence_name<'a>(display_name: Option<&'a str>, username: &'a str) -> &'a str {
    display_name
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(username)
}
