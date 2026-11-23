//! Flat S2C room events: snapshot, control, presence.
//!
//! Thin re-export of [`crate::shared::snapshot`].
//! Snapshot/control/presence ride the room fan-out (ticker and mutation
//! paths); rejection and errors answer the sender's socket only.
