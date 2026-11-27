//! Room vocabulary: the room state record and its value types. Shared by
//! the domain rules, the store, and the schema. The client-facing projections
//! live with the wire shapes that carry them (`shared::room`).

pub mod action_detail;
pub mod actionlog;
pub mod caller;
pub mod items;
pub mod media;
pub mod participant;
pub mod playback;
pub mod playlist;
pub mod presence;
pub mod security_record;
pub mod split;
pub mod sponsor;
pub mod state;

pub use actionlog::ActionLogEntry;
pub use actionlog::ActionLogSnapshotEntry;
pub use caller::{Caller, SiteRole};
pub use items::{DurableItem, ResolvedItem};
pub use media::{AudioTrack, MediaStream, TextTrack, TrackKind};
pub use participant::{Creator, Participant, PlaybackWait, StallNotice};
pub use playback::Playback;
pub use playlist::{ItemSourceKind, PlaylistChapter, PlaylistItem, SourceKind};
pub use presence::{CursorPointer, PresenceFields, SeekPreview, ViewerMediaPreference};
pub use security_record::RoomSecurity;
pub use split::{DurableRoom, EphemeralRoom, SplitRoom};
pub use sponsor::{
    PendingSkip, SKIP_GRACE_MS, SPONSOR_CATEGORIES, SkipRecord, SponsorActionType,
    SponsorBlockPatch, SponsorBlockSettings, SponsorCategory, SponsorMode, SponsorPlayback,
    SponsorSegment,
};
pub use state::{OwnerKind, Role, RoomState, create_room_state, youtube_iframe_effective};
