//! Room display name: the optional name shown in the header and
//! My rooms instead of the slug.
//!
//! The slug stays the room id, the URL, and the telemetry key. The name is
//! never logged or shipped to telemetry.
//!
//! # Authorization boundary
//!
//! Permission checks are **not** done here. The caller (WS dispatch) verifies
//! the caller's room role first — owner or moderator — and only then calls
//! into this module with an already authorized request. These functions
//! mutate the room state unconditionally.

use bakawatch_schema::instant::from_unix_millis;
use thiserror::Error;

use bakawatch_schema::room::RoomState;

/// Errors from room display-name changes ([`set_display_name`]).
#[derive(Debug, Error, PartialEq, Eq)]
pub enum DisplayNameError {
    /// The trimmed name is longer than [`MAX_ROOM_DISPLAY_NAME_LEN`] characters.
    #[error("display name must be at most 64 characters")]
    TooLong,
    /// The trimmed name contains control characters.
    #[error("display name must not contain control characters")]
    InvalidCharacters,
}

/// Maximum room display-name length in characters.
pub const MAX_ROOM_DISPLAY_NAME_LEN: usize = 64;

/// Set the room display name: `Some(name)` stores the trimmed value, `None`
/// (or a blank name) clears back to the slug. Names longer than
/// [`MAX_ROOM_DISPLAY_NAME_LEN`] characters or containing control characters
/// are rejected. Admission is untouched (this is not an admission change);
/// callers still fan out `room:snapshot` so clients learn the new name. See
/// the module docs for the authorization boundary.
pub fn set_display_name(
    state: &mut RoomState,
    name: Option<&str>,
    now_ms: i64,
) -> Result<(), DisplayNameError> {
    let trimmed = name.map(str::trim).filter(|s| !s.is_empty());
    if let Some(name) = trimmed {
        if name.chars().count() > MAX_ROOM_DISPLAY_NAME_LEN {
            return Err(DisplayNameError::TooLong);
        }
        if name.chars().any(char::is_control) {
            return Err(DisplayNameError::InvalidCharacters);
        }
        state.display_name = Some(name.to_owned());
    } else {
        state.display_name = None;
    }
    state.updated_at = from_unix_millis(now_ms);
    Ok(())
}
