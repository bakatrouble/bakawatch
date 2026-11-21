//! Room display name (SYNC-202 step 1).
//!
//! Moved to [`bakasync_domain::room_display_name`]; this module re-exports
//! every item so existing `crate::realtime::room_display_name::*` paths keep
//! working unchanged.

pub use bakasync_domain::room_display_name::{
    DisplayNameError, MAX_ROOM_DISPLAY_NAME_LEN, set_display_name,
};
