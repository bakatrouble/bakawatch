//! Flat S2C room events: snapshot, control, presence.
//!
//! Pure serde projections over [`RoomState`](crate::room::RoomState) with no
//! transport dependency. Realtime builds its `room:snapshot` /
//! `room:control` / `presence:batch` envelopes from these structs directly;
//! `ServerMessage` (in `bakawatch-ws`) wraps them for the wire.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use crate::room::ActionLogSnapshotEntry;
use crate::room::PresenceFields;
use crate::room::SponsorMode;
use crate::room::{Participant, Playback, PlaylistItem, Role, RoomState};
use crate::shared::room::security::RoomSecurityPublic;

/// Shared playback position: the anchor block plus the playlist index.
/// Nested by [`RoomStateView`] and [`RoomPlaybackPayload`] so the two
/// `room:control` shapes and the snapshot share one definition.
/// @openapi
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackPosition {
    /// Playback anchor block of the room state.
    pub playback: Playback,
}

impl From<&RoomState> for PlaybackPosition {
    /// Build the position slice from `state`.
    fn from(state: &RoomState) -> Self {
        Self {
            playback: state.playback.clone(),
        }
    }
}

/// Shared room-state view: the playlist slice plus the playback position,
/// the live revision and the room instance. Nested by the snapshot, the
/// join/ticker `room:control` shape, and the REST playlist state response, so
/// the three carry one definition. `revision` is the live fence: every commit
/// moves it, durable or ephemeral, and it is the ordering key clients compare
/// within one room instance. `instance_id` identifies the room instance: a
/// frame of another instance (a room deleted and created again under the same
/// slug) is never applied to this one.
/// @openapi
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomStateView {
    /// Playlist items in order.
    pub playlist: Vec<PlaylistItem>,
    /// Playback anchor plus the current index.
    pub position: PlaybackPosition,
    /// Live revision of the commit that produced this view; the ordering key
    /// within one room instance.
    pub revision: u64,
    /// The room instance id: a uuid fixed at creation and kept across renames.
    pub instance_id: uuid::Uuid,
}

impl From<&RoomState> for RoomStateView {
    /// Build the state view from `state`.
    fn from(state: &RoomState) -> Self {
        Self {
            playlist: state.playlist.clone(),
            position: PlaybackPosition::from(state),
            revision: state.revision,
            instance_id: state.instance_id,
        }
    }
}

/// `room:snapshot` payload: the full public room projection. `displayName`
/// is null when unset; unknown future state fields never ride along.
///
/// Matches [`crate::realtime::dispatch::snapshot::build_snapshot_message`]:
/// the payload repeats `roomId` alongside the nested projection.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct RoomSnapshotPayload {
    /// Room the snapshot belongs to.
    pub room_id: String,
    /// User ids holding the owner role, sorted.
    pub owners: Vec<String>,
    /// Display name, null when unset (falls back to the slug).
    pub display_name: Option<String>,
    /// Shared playlist + position + revision slice.
    pub state: RoomStateView,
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
    /// SponsorBlock settings with every known category filled in (defaults
    /// included): `enabled` plus the mode of each category.
    pub sponsor_block: SponsorBlockView,
    /// Custom-slug rooms are permanent; random-slug rooms are swept.
    pub permanent: bool,
    /// When the room was last updated.
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
    /// Room generation.
    pub generation: u64,
}

/// SponsorBlock settings as the snapshot carries them: `enabled` and the
/// effective mode of every known category.
/// @openapi
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SponsorBlockView {
    /// Whether SponsorBlock applies to the room.
    pub enabled: bool,
    /// Effective mode per category id.
    pub categories: BTreeMap<String, SponsorMode>,
}

/// The snapshot view of the room's SponsorBlock settings (defaults applied).
impl From<&RoomState> for SponsorBlockView {
    fn from(state: &RoomState) -> Self {
        let settings = state.sponsor_block.clone().unwrap_or_default();
        SponsorBlockView {
            enabled: settings.enabled,
            categories: settings.effective(),
        }
    }
}

/// Room structure snapshot.
///
/// The payload carries the public security view (never hash/salt) and the
/// action log newest-first. Emitted on join and after every mutation.
#[derive(Clone, Debug, Serialize)]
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
    /// Shared playlist + position + revision slice.
    pub state: RoomStateView,
}

impl From<&RoomState> for RoomStructurePayload {
    /// Build the join/ticker payload from `state`.
    fn from(state: &RoomState) -> Self {
        Self {
            room_id: state.room_id.clone(),
            state: RoomStateView::from(state),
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
    /// Shared playback anchor plus the current index.
    pub position: PlaybackPosition,
    /// When the room was last updated.
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
    /// Server wall clock (ms) when the event was published.
    pub server_wall_now_ms: i64,
    /// The room instance id: a frame of another instance is never applied.
    pub instance_id: uuid::Uuid,
}

impl RoomPlaybackPayload {
    /// Build the playback-mutation payload from `state`.
    #[must_use]
    pub fn of(state: &RoomState, server_wall_now_ms: i64) -> Self {
        Self {
            generation: state.generation,
            position: PlaybackPosition::from(state),
            updated_at: state.updated_at,
            server_wall_now_ms,
            instance_id: state.instance_id,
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

/// Room structure-change notice.
///
/// Emitted when the playlist changes (join included), and by the ticker when
/// the cached playlist differs from the last one it saw. The join and ticker
/// shape carries `{roomId, state: {playlist, position: {playback}, revision,
/// instanceId}}`; the playback-mutation shape carries `{generation, position:
/// {playback}, updatedAt, serverWallNowMs, instanceId}`.
///
/// Ordering: a client keeps the highest `revision` (and `generation`) it
/// applied for the room instance identified by `instanceId`, and drops any frame
/// older than that, whichever node or path sent it. A frame of another instance
/// is dropped too: the instance changes only by a join reply (see the web
/// client's control clock).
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
            payload: RoomControlPayload::Structure(RoomStructurePayload::from(state)),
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

/// One viewer in `presence:batch`: identity plus the nested presence
/// heartbeat the Users strip renders. The heartbeat nests the shared
/// [`PresenceFields`] so snapshots and batches share one definition.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct PresenceEntry {
    pub user_id: String,
    pub role: Role,
    pub username: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub connected_at: OffsetDateTime,
    /// Per-viewer heartbeat plus per-item preferences.
    pub presence: PresenceFields,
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

/// Per-user clock batch (~250 ms cadence).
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

impl RoomSnapshotPayload {
    /// Build the [`RoomSnapshotPayload`] projection for `state`.
    #[must_use]
    pub fn of(
        state: &RoomState,
        youtube_iframe_default: bool,
        permanent: bool,
    ) -> RoomSnapshotPayload {
        RoomSnapshotPayload {
            room_id: state.room_id.clone(),
            owners: state.owner_ids(),
            display_name: state.display_name.clone(),
            state: RoomStateView::from(state),
            participants: state.participants.clone(),
            action_log: Vec::from(state),
            room_security: RoomSecurityPublic::from(state),
            youtube_iframe: state.youtube_iframe_effective(youtube_iframe_default),
            youtube_iframe_override: state.youtube_iframe,
            sponsor_block: SponsorBlockView::from(state),
            permanent,
            updated_at: state.updated_at,
            generation: state.generation,
        }
    }
}
