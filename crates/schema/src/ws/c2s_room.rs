//! Flat C2S room messages: join and delete.
//!
//! Thin re-export of [`crate::shared::join_msg`].
//! `room:join` is never gated; `room:delete` requires the owner role.
