//! In-process fan-out for S2C events (PLAN §2.2).
//!
//! Thin re-export of [`bakasync_domain::fanout`] (SYNC-204 step 3). Valkey
//! pub/sub is explicitly not used (PLAN §8); fan-out stays in-process.
//! Behaviour is unchanged; `realtime` imports from the domain crate directly.

pub use bakasync_domain::fanout::{FANOUT_CAPACITY, Fanout, FanoutEvent};
