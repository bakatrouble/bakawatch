//! Flat S2C room events: snapshot, control, presence, and errors.
//!
//! Snapshot/control/presence ride the room fan-out (ticker and mutation
//! paths); rejection and errors answer the sender's socket only. Events that
//! carry a nested `payload` object model it as an ordinary typed field — the
//! flat envelope itself has no `payload` key. Every constructor in
//! `realtime::dispatch` serialises these structs, so the AsyncAPI document is
//! generated from the types the server really sends.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::realtime::actionlog::{ActionLogSnapshotEntry, action_log_newest_first};
use crate::realtime::room_security::{RoomSecurityPublic, public_projection};
use crate::realtime::state::{
    Participant, Playback, PlaylistItem, RoomState, is_permanent, youtube_iframe_effective,
};

/// `room:snapshot` payload: the full public room projection. `displayName`
/// is null when unset; unknown future state fields never ride along.
///
/// Matches [`crate::realtime::dispatch::snapshot::build_snapshot_value`]:
/// the payload repeats `roomId` alongside the nested projection.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct RoomSnapshotPayload {
    /// Room the snapshot belongs to.
    pub room_id: String,
    /// Persisted owner id.
    pub owner_id: String,
    /// Display name, null when unset (falls back to the slug).
    pub display_name: Option<String>,
    /// Playlist items in order.
    pub playlist: Vec<PlaylistItem>,
    /// Index of the current playlist item.
    pub current_index: usize,
    /// Playback anchor block of the room state.
    pub playback: Playback,
    /// Participants keyed by user id.
    pub participants: HashMap<String, Participant>,
    /// Action log, newest first.
    pub action_log: Vec<ActionLogSnapshotEntry>,
    /// Public security view (never hash/salt).
    pub room_security: RoomSecurityPublic,
    /// Effective YouTube IFrame value (room override over server default).
    pub youtube_iframe: bool,
    /// Per-room override, null when unset.
    pub youtube_iframe_override: Option<bool>,
    /// Custom-slug rooms are permanent; random-slug rooms are swept.
    pub permanent: bool,
    /// Server clock (ms) of the room's last update.
    pub updated_at: i64,
    /// Room generation.
    pub generation: u64,
    /// Structure revision that moved.
    pub structural_revision: u64,
}

/// Build the [`RoomSnapshotPayload`] projection for `state`.
#[must_use]
pub fn snapshot_payload(state: &RoomState, youtube_iframe_default: bool) -> RoomSnapshotPayload {
    RoomSnapshotPayload {
        room_id: state.room_id.clone(),
        owner_id: state.owner_id.clone(),
        display_name: state.display_name.clone(),
        playlist: state.playlist.clone(),
        current_index: state.current_index,
        playback: state.playback.clone(),
        participants: state.participants.clone(),
        action_log: action_log_newest_first(state),
        room_security: public_projection(state),
        youtube_iframe: youtube_iframe_effective(state, youtube_iframe_default),
        youtube_iframe_override: state.youtube_iframe,
        permanent: is_permanent(state),
        updated_at: state.updated_at,
        generation: state.generation,
        structural_revision: state.structural_revision,
    }
}

/// Room structure snapshot (PLAN §2.3).
///
/// The payload carries the public security view (never hash/salt) and the
/// action log newest-first. Emitted on join and after every mutation.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "room:snapshot"
pub struct RoomSnapshotMessage {
    /// Message name, fixed to `room:snapshot`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Room the snapshot belongs to.
    pub room_id: String,
    /// Full room projection: playlist, playback, participants, action log.
    pub payload: RoomSnapshotPayload,
}

impl RoomSnapshotMessage {
    /// Wire name of this message.
    pub const TYPE: &'static str = "room:snapshot";

    /// Build the snapshot envelope for `room_id` and its projection.
    #[must_use]
    pub fn new(room_id: String, payload: RoomSnapshotPayload) -> Self {
        Self {
            msg_type: Self::TYPE.to_owned(),
            room_id,
            payload,
        }
    }
}

/// `room:control` payload from the join and ticker emitters.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct RoomStructurePayload {
    /// Room the state belongs to.
    pub room_id: String,
    /// Index of the current playlist item.
    pub current_index: usize,
    /// Playback anchor block of the room state.
    pub playback: Playback,
    /// Structure revision that moved.
    pub structural_revision: u64,
}

impl RoomStructurePayload {
    /// Build the join/ticker payload from `state`.
    #[must_use]
    pub fn of(state: &RoomState) -> Self {
        Self {
            room_id: state.room_id.clone(),
            current_index: state.current_index,
            playback: state.playback.clone(),
            structural_revision: state.structural_revision,
        }
    }
}

/// `room:control` payload from the playback-mutation emitter.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct RoomPlaybackPayload {
    /// Room generation.
    pub generation: u64,
    /// Playback anchor block of the room state.
    pub playback: Playback,
    /// Index of the current playlist item.
    pub current_index: usize,
    /// Server clock (ms) of the room's last update.
    pub updated_at: i64,
    /// Server wall clock (ms) when the event was published.
    pub server_wall_now_ms: i64,
}

impl RoomPlaybackPayload {
    /// Build the playback-mutation payload from `state`.
    #[must_use]
    pub fn of(state: &RoomState, server_wall_now_ms: i64) -> Self {
        Self {
            generation: state.generation,
            playback: state.playback.clone(),
            current_index: state.current_index,
            updated_at: state.updated_at,
            server_wall_now_ms,
        }
    }
}

/// The two `room:control` payload shapes, told apart by their keys.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(untagged)]
/// @openapi
pub enum RoomControlPayload {
    /// Join and ticker shape.
    Structure(RoomStructurePayload),
    /// Playback-mutation shape.
    Playback(RoomPlaybackPayload),
}

/// Room structure-change notice (PLAN §2.3).
///
/// Emitted whenever `structural_revision` moves (join included). The join
/// and ticker shape carries `{roomId, currentIndex, playback,
/// structuralRevision}`; the playback-mutation shape carries `{generation,
/// playback, currentIndex, updatedAt, serverWallNowMs}`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "room:control"
pub struct RoomControlMessage {
    /// Message name, fixed to `room:control`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Room the event belongs to.
    pub room_id: String,
    /// Revision-scoped room state; one of the two emitter shapes.
    pub payload: RoomControlPayload,
}

impl RoomControlMessage {
    /// Wire name of this message.
    pub const TYPE: &'static str = "room:control";

    /// Build the join/ticker `room:control` envelope for `state`.
    #[must_use]
    pub fn structure(state: &RoomState) -> Self {
        Self {
            msg_type: Self::TYPE.to_owned(),
            room_id: state.room_id.clone(),
            payload: RoomControlPayload::Structure(RoomStructurePayload::of(state)),
        }
    }

    /// Build the playback-mutation `room:control` envelope for `state`.
    #[must_use]
    pub fn playback(state: &RoomState, server_wall_now_ms: i64) -> Self {
        Self {
            msg_type: Self::TYPE.to_owned(),
            room_id: state.room_id.clone(),
            payload: RoomControlPayload::Playback(RoomPlaybackPayload::of(
                state,
                server_wall_now_ms,
            )),
        }
    }
}

/// One viewer in `presence:batch`: identity plus the live heartbeat the Users strip renders.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct PresenceEntry {
    pub user_id: String,
    /// `owner`, `moderator` or `guest`.
    pub role: String,
    pub username: Option<String>,
    pub connected_at: i64,
    pub paused: bool,
    pub loading: bool,
    /// Client error text, or null when the viewer has none.
    pub error: Option<String>,
    pub current_time_ms: f64,
    /// Server clock (ms) of the viewer's last presence update.
    pub updated_at: i64,
}

/// `presence:batch` payload: one entry per participant.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct PresenceBatchBody {
    pub room_id: String,
    pub entries: Vec<PresenceEntry>,
}

impl PresenceBatchBody {
    /// Build the batch body for `room_id`.
    #[must_use]
    pub fn new(room_id: &str, entries: Vec<PresenceEntry>) -> Self {
        Self {
            room_id: room_id.to_owned(),
            entries,
        }
    }
}

/// Per-user clock batch (~250 ms cadence, PLAN §2.3).
///
/// Entries carry per-user clocks plus `localPlayback` state once presence
/// write-back lands; the ticker builds them from room participants.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "presence:batch"
pub struct PresenceBatchMessage {
    /// Message name, fixed to `presence:batch`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Room the batch belongs to.
    pub room_id: String,
    /// `{roomId, entries}` — one entry per participant.
    pub payload: PresenceBatchBody,
}

impl PresenceBatchMessage {
    /// Wire name of this message.
    pub const TYPE: &'static str = "presence:batch";

    /// Build the batch envelope for `room_id`.
    #[must_use]
    pub fn new(room_id: &str, entries: Vec<PresenceEntry>) -> Self {
        Self {
            msg_type: Self::TYPE.to_owned(),
            room_id: room_id.to_owned(),
            payload: PresenceBatchBody::new(room_id, entries),
        }
    }
}
