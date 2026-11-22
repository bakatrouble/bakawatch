//! Flat C2S room messages: join and delete.
//!
//! Thin re-export of [`bakasync_wire::join_msg`].
//! `room:join` is never gated; `room:delete` requires the owner role.

pub use bakasync_wire::join_msg::{RoomDeleteMessage, RoomJoinMessage, SessionKind};
