//! The playlist REST pipeline: authorize the caller against the room, apply
//! the reducer, persist, fan out, and resolve queued media. The api maps the
//! results to HTTP; the socket commands keep their own path.

pub mod auth;
pub mod mutation;
pub mod persist;

use crate::playlist::cmd::PlaylistCmdError;

use self::auth::AuthDeny;

/// Why a playlist REST request was refused or failed.
#[derive(Debug)]
pub enum PlaylistRestError {
    /// The body or a field is not acceptable.
    InvalidPayload,
    /// No such room.
    RoomNotFound,
    /// No such playlist item.
    ItemNotFound,
    /// No such preview.
    PreviewNotFound,
    /// The room playlist is full.
    PlaylistLimit,
    /// The pasted link names a Jellyfin series or season: it imports through
    /// the playlist preview, not as one item.
    PreviewRequired,
    /// The URL was refused by the SSRF gate (the reason is public).
    Ssrf(String),
    /// The caller may not do this; the detail says why.
    Unauthorized(&'static str),
    /// A store or session failure.
    Internal,
}

impl From<AuthDeny> for PlaylistRestError {
    fn from(deny: AuthDeny) -> Self {
        match deny {
            AuthDeny::Internal => Self::Internal,
            AuthDeny::Unauthorized(detail) => Self::Unauthorized(detail),
        }
    }
}

impl From<&PlaylistCmdError> for PlaylistRestError {
    fn from(error: &PlaylistCmdError) -> Self {
        match error {
            PlaylistCmdError::Limit => Self::PlaylistLimit,
            PlaylistCmdError::Ssrf(reason) => Self::Ssrf(reason.clone()),
            PlaylistCmdError::NotFound => Self::ItemNotFound,
            PlaylistCmdError::Unauthorized => {
                Self::Unauthorized("owner or moderator role required for playlist mutations")
            }
            PlaylistCmdError::OutOfRange | PlaylistCmdError::BadPayload => Self::InvalidPayload,
            PlaylistCmdError::SelectLocked => {
                Self::Unauthorized("row clicks never switch the playing item")
            }
        }
    }
}
