//! Action-log helpers (SYNC-202 step 1).
//!
//! Moved to [`bakasync_domain::actionlog`]; this module re-exports every
//! item so existing `crate::realtime::actionlog::*` paths keep working
//! unchanged.

pub use bakasync_domain::actionlog::{
    ActionLogSnapshotEntry, TransferReason, action_log_limit, action_log_newest_first,
    append_with_limit, persisted_newest_first, record_ownership_transfer, snapshot_entry,
    transfer_entry_with_reason, transfer_payload,
};
