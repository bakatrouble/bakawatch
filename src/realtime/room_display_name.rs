//! Room display name (SYNC-150): the optional name shown in the header and
//! My rooms instead of the slug.
//!
//! The slug stays the room id, the URL, and the telemetry key. The name is
//! never logged or shipped to telemetry (see [`crate::telemetry::redact`]).
//!
//! # Authorization boundary
//!
//! Permission checks are **not** done here. The caller (WS dispatch) verifies
//! the caller's room role first — owner or moderator — and only then calls
//! into this module with an already authorized request. These functions
//! mutate the room state unconditionally.

use thiserror::Error;

use super::state::RoomState;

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
        if name.chars().any(|c| c.is_control()) {
            return Err(DisplayNameError::InvalidCharacters);
        }
        state.display_name = Some(name.to_owned());
    } else {
        state.display_name = None;
    }
    state.updated_at = now_ms;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::state::{OwnerKind, create_room_state};
    use super::*;

    fn sample_state() -> RoomState {
        create_room_state("room-1", "owner-1", OwnerKind::User, 1_700_000_000_000)
    }

    #[test]
    fn set_trims_and_clears_on_blank() {
        let mut s = sample_state();
        assert_eq!(s.display_name, None);
        set_display_name(&mut s, Some("  Cozy Movie Night  "), 100).expect("set");
        assert_eq!(s.display_name.as_deref(), Some("Cozy Movie Night"));
        assert_eq!(s.updated_at, 100);
        // Blank (or missing) clears back to the slug.
        set_display_name(&mut s, Some("   "), 200).expect("clear");
        assert_eq!(s.display_name, None);
        set_display_name(&mut s, None, 300).expect("clear");
        assert_eq!(s.display_name, None);
        assert_eq!(s.updated_at, 300);
    }

    #[test]
    fn rejects_overlong_and_control_characters() {
        let mut s = sample_state();
        let long = "n".repeat(MAX_ROOM_DISPLAY_NAME_LEN + 1);
        assert_eq!(
            set_display_name(&mut s, Some(&long), 100),
            Err(DisplayNameError::TooLong)
        );
        assert_eq!(s.display_name, None, "rejected change stores nothing");
        // Exactly 64 characters (counted in chars, not bytes) still fits,
        // unicode included.
        let ok = "カ".repeat(MAX_ROOM_DISPLAY_NAME_LEN);
        set_display_name(&mut s, Some(&ok), 101).expect("64 chars fit");
        assert_eq!(s.display_name.as_deref(), Some(ok.as_str()));
        assert_eq!(
            set_display_name(&mut s, Some("bad\x07name"), 102),
            Err(DisplayNameError::InvalidCharacters)
        );
        assert_eq!(
            set_display_name(&mut s, Some("bad\nname"), 103),
            Err(DisplayNameError::InvalidCharacters)
        );
        assert_eq!(s.display_name.as_deref(), Some(ok.as_str()));
    }

    #[test]
    fn leaves_admission_alone() {
        let mut s = sample_state();
        let version = s.room_security.admission_version;
        set_display_name(&mut s, Some("Lounge"), 100).expect("set");
        assert_eq!(s.room_security.admission_version, version);
    }
}
