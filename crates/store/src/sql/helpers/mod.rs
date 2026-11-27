//! Per-entity SQL helpers for [`SqlStore`](super::SqlStore).
//!
//! One module per entity holds its operations as associated functions on
//! `SqlStore`: `accounts`, `identities`, `rooms`, and `audit_log`. The room
//! splits its internals further into `room_load` (batched reads),
//! `room_rows` (row <-> record conversions) and `room_write` (the
//! transaction-scoped writer).
//!
//! The connection or transaction an operation acts on is an argument, so a
//! read inside a caller's write transaction sees that transaction's
//! uncommitted rows.

mod accounts;
mod audit_log;
mod identities;
pub(crate) mod room_load;
mod room_rows;
mod room_write;
mod rooms;
