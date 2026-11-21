//! Room state: the persisted per-room record (`PLAN.md` §2.4, §4).
//!
//! The [`RoomState`] JSON in `room:{id}:state` carries the persisted owner
//! (`ownerId` + `ownerKind`), the playlist, playback anchor, participants,
//! bounded action log, and room security block. Wire names are camelCase.
//!
//! Ownership is never derived from presence: only
//! [`ownership::transfer_ownership`] changes it, updating the owner fields
//! and appending the action-log entry in one mutation.

pub mod actionlog;
pub mod admission;
pub mod argon;
pub mod delete;
pub mod delete_store;
pub mod dispatch;
pub mod gate;
pub mod identity;
pub mod ownership;
pub mod playback;
pub mod playback_decode;
pub mod playlist_advance;
pub mod playlist_cmd;
pub mod playlist_duration;
pub mod playlist_first_play;
pub mod playlist_import;
pub mod playlist_live;
pub mod playlist_local;
pub mod playlist_mint;
pub mod playlist_stale_refresh;

pub mod playlist_preview;
pub mod playlist_reclaim;
pub mod playlist_thumbnail;
pub mod presence;
pub mod room_display_name;
pub mod room_security;
pub mod slugs;
pub mod state;
pub mod store;
pub mod sweep;

#[cfg(test)]
mod advance_gate_tests;
#[cfg(test)]
mod seek_log_tests;
#[cfg(test)]
mod timeline_tests;

/// Spawned-kevy server for the realtime tests (SYNC-218): tests connect the
/// store's Valkey-backed [`Store`](bakasync_store::valkey::Store) through
/// [`bakasync_store::test_helpers`], never an in-memory map.
#[cfg(test)]
#[path = "../../../../tests/support/kevy_server.rs"]
mod kevy_server;

/// Connect the store's Valkey-backed token store to a fresh spawned kevy
/// server, or `None` (the test skips) when kevy is unavailable.
#[cfg(test)]
pub(crate) async fn token_store() -> Option<(kevy_server::KevyServer, bakasync_store::valkey::Store)>
{
    let server = kevy_server::KevyServer::try_start()?;
    let store = bakasync_store::test_helpers::connect_store(&server.url())
        .await
        .expect("connect to kevy");
    Some((server, store))
}

pub use actionlog::{
    ActionLogSnapshotEntry, TransferReason, action_log_limit, action_log_newest_first,
    append_with_limit, persisted_newest_first, record_ownership_transfer, snapshot_entry,
    transfer_entry_with_reason, transfer_payload,
};
pub use ownership::{
    OwnerKindResolver, prune_successor, transfer_ownership, transfer_ownership_on_prune,
};
pub use playback::{
    MAX_PLAYBACK_RATE, MAX_POSITION_MS, MIN_PLAYBACK_RATE, PlaybackError, PlaybackOp,
    apply_command, apply_loop_playlist, apply_loop_video, apply_pause, apply_play, apply_rate,
    apply_seek, control_event as playback_control_event,
};
pub use playback_decode::{PlaybackCommand, decode_command};
pub use presence::{
    MAX_VIEWER_PREFERENCES, PresenceError, PresenceFields, SeekPreview, ViewerMediaPreference,
    apply_participant_update, apply_seek_preview, apply_viewer_preferences, presence_entry,
};
pub use room_display_name::{DisplayNameError, MAX_ROOM_DISPLAY_NAME_LEN, set_display_name};
pub use room_security::{
    ParticipantRoleError, RoomSecurityError, RoomSecurityPublic, clear_join_password,
    public_projection, set_default_role, set_join_password, set_participant_role,
    set_youtube_iframe, verify_join_password,
};
pub use state::{
    ActionLogEntry, Creator, LoopMode, OwnerKind, Participant, Playback, PlaylistItem, Role,
    RoomSecurity, RoomState, add_participant, append_action_log, create_room_state, is_permanent,
    now_ms, remove_participant,
};
pub use store::{
    CasOutcome, ROOM_STATE_CAS_MAX_ATTEMPTS, RoomStateUpdateError, RoomStoreError, SaveRoomState,
    StoreOwnerKindResolver, room_state_update, room_state_update_with,
};
