//! Flat C2S room messages: join and delete.
//!
//! Thin re-export of [`bakasync_domain::join_msg`].
//! `room:join` is never gated; `room:delete` requires the owner role.

pub use bakasync_domain::join_msg::{RoomDeleteMessage, RoomJoinMessage, SessionKind};
