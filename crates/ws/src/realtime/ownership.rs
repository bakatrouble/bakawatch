//! Persisted ownership: the only path that changes a room's owner
//! (SYNC-202 step 1).
//!
//! Moved to [`bakasync_domain::ownership`]; this module re-exports every
//! item so existing `crate::realtime::ownership::*` paths keep working
//! unchanged.

pub use bakasync_domain::ownership::{
    OWNERSHIP_TRANSFERRED_ACTION, OwnerKindResolver, prune_successor, transfer_ownership,
    transfer_ownership_on_prune,
};
