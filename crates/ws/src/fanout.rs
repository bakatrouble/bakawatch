//! In-process fan-out for S2C events.
//!
//! Thin re-export of [`bakasync_wire::fanout`]. Valkey
//! pub/sub is explicitly not used; fan-out stays in-process.
//! Behaviour is unchanged; `realtime` imports from the domain crate directly.

pub use bakasync_wire::fanout::{FANOUT_CAPACITY, Fanout, FanoutEvent};
