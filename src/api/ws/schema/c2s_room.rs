//! Flat C2S room messages: join and delete.
//!
//! Thin re-export of [`bakasync_domain::join_msg`] (SYNC-204 step 3).
//! `room:join` is never gated; `room:delete` requires the owner role (§2.4).

pub use bakasync_domain::join_msg::{RoomDeleteMessage, RoomJoinMessage, SessionKind};
