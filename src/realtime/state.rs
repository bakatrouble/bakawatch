//! Persisted room state record and pure state helpers (SYNC-202 step 1).
//!
//! Moved to [`bakasync_domain::state`]; this module re-exports every item so
//! existing `crate::realtime::state::*` paths keep working unchanged.

pub use bakasync_domain::state::{
    ActionLogEntry, Creator, LoopMode, OwnerKind, Participant, Playback, PlaylistItem, Role,
    RoomSecurity, RoomState, add_participant, append_action_log, create_room_state, is_permanent,
    now_ms, remove_participant, youtube_iframe_effective,
};
