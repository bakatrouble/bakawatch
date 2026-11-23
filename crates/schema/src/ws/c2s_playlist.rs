//! Flat C2S playlist queue and write-back commands (T12).
//!
//! Thin re-export of [`crate::shared::playlist_msg`].
//! Owner or moderator only. Queue ops fan out `room:snapshot`;
//! player write-backs stamp item state.
