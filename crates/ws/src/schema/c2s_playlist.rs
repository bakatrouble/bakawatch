//! Flat C2S playlist queue and write-back commands (T12).
//!
//! Thin re-export of [`bakasync_schema::playlist_msg`].
//! Owner or moderator only. Queue ops fan out `room:snapshot`;
//! player write-backs stamp item state.

pub use bakasync_schema::playlist_msg::{
    PlaylistAdvanceMessage, PlaylistItemDurationMessage, PlaylistItemErrorMessage,
    PlaylistItemTitleMessage, PlaylistSelectMessage,
};

pub use super::c2s_playlist_cmd::{PlaylistCommand, decode_playlist_command};
