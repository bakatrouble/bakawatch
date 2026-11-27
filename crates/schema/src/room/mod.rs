//! Room vocabulary: the room state record and the projections the wire
//! shapes read from it. Shared by the domain rules, the store, and the
//! schema.

use serde::{Deserialize, Serialize};

pub mod action_detail;
pub mod actionlog;
pub mod caller;
pub mod items;
pub mod media;
pub mod playback;
pub mod playlist;
pub mod presence;
pub mod split;
pub mod sponsor;
pub mod state;

pub use actionlog::{
    ActionLogSnapshotEntry, action_log_newest_first, persisted_newest_first, snapshot_entry,
};
pub use caller::{Caller, SiteRole};
pub use items::{DurableItem, ResolvedItem};
pub use media::{AudioTrack, MediaStream, TextTrack, TrackKind};
pub use playback::Playback;
pub use playlist::{ItemSourceKind, PlaylistChapter, PlaylistItem, SourceKind};
pub use presence::{CursorPointer, PresenceFields, SeekPreview, ViewerMediaPreference};
pub use split::{DurableRoom, EphemeralRoom, SplitRoom};
pub use sponsor::{
    PendingSkip, SKIP_GRACE_MS, SPONSOR_CATEGORIES, SkipRecord, SponsorActionType,
    SponsorBlockPatch, SponsorBlockSettings, SponsorCategory, SponsorMode, SponsorPlayback,
    SponsorSegment,
};
pub use state::{
    ActionLogEntry, Creator, OwnerKind, Participant, PlaybackWait, Role, RoomSecurity, RoomState,
    StallNotice, create_room_state, youtube_iframe_effective,
};

// Public room-security projection: the join-password flag and the
// admission and role settings a client may see.

/// The client-facing room-security view: exactly `{joinPasswordEnabled,
/// joinPasswordUpdatedAt, admissionVersion, defaultJoinRole}`. The hash and
/// salt are never included.
/// @openapi
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomSecurityPublic {
    pub join_password_enabled: bool,
    #[serde(
        with = "time::serde::rfc3339::option",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub join_password_updated_at: Option<time::OffsetDateTime>,
    pub admission_version: u64,
    pub default_join_role: Role,
}

/// Build the client-facing projection of the room's security block.
#[must_use]
pub fn public_projection(state: &RoomState) -> RoomSecurityPublic {
    let security = &state.room_security;
    RoomSecurityPublic {
        join_password_enabled: security.join_password_enabled,
        join_password_updated_at: security.join_password_updated_at,
        admission_version: security.admission_version,
        default_join_role: security.default_join_role,
    }
}
