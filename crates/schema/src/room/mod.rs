//! Room vocabulary: the room state record and the projections the wire
//! shapes read from it. Shared by the domain rules, the store, and the
//! schema.

pub mod actionlog;
pub mod caller;
pub mod presence;
pub mod security;
pub mod split;
pub mod state;

pub use actionlog::{
    ActionLogSnapshotEntry, action_log_newest_first, persisted_newest_first, snapshot_entry,
};
pub use caller::{Caller, SiteRole};
pub use presence::{PresenceFields, SeekPreview, ViewerMediaPreference};
pub use security::{RoomSecurityPublic, public_projection};
pub use split::{DurableRoom, EphemeralRoom};
pub use state::{
    ActionLogEntry, Creator, LoopMode, OwnerKind, Participant, Playback, PlaylistItem, Role,
    RoomSecurity, RoomState, create_room_state, youtube_iframe_effective,
};
