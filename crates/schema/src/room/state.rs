//! Room state: the record every room carries, with the small value types it
//! nests (roles, owner kind, playlist items, playback, participants, the
//! action-log entry, and the join-password record). Pure data and the
//! constructors that keep it well formed; the rules that change a room live
//! in `bakawatch-realtime` (rules) and `bakawatch-store` (publish and slugs).

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use super::presence::{PresenceFields, SeekPreview};
use super::sponsor::{SponsorBlockSettings, SponsorPlayback, SponsorSegment};

/// Who owns a room: a logged-in user id, or an anonymous `userId` identity.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OwnerKind {
    /// Logged-in owner (local account or OIDC-linked user id).
    #[default]
    User,
    /// Anonymous owner (browser-kept `userId + userSecret` pair).
    Anonymous,
}

/// Room role: owner/moderator may mutate, guest may not; security ops stay owner-only.
/// @openapi
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Owner,
    Moderator,
    #[default]
    Guest,
}

/// Audit record of who created the room (stable across ownership transfers).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Creator {
    pub id: String,
    pub kind: OwnerKind,
}

/// One chapter of a playlist item: a labelled span of the timeline.
/// Sorted by start, inside the item's duration, never overlapping the next.
/// @openapi
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistChapter {
    /// Chapter start on the item timeline (ms).
    pub start_ms: u64,
    /// Chapter end on the item timeline (ms), after the start.
    pub end_ms: u64,
    /// Chapter title from the extractor; empty when the extractor gave none.
    #[serde(default)]
    pub title: String,
}

/// One playlist entry. Anything beyond the core fields rides along in `extra`.
/// @openapi
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistItem {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub source_kind: String,
    #[serde(default)]
    pub playback_mode: String,
    #[serde(default)]
    pub source_url: String,
    #[serde(default)]
    pub playable_url: String,
    #[serde(default)]
    pub ingest_status: String,
    /// Chapters from the resolver (two or more, or none). Omitted when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chapters: Vec<PlaylistChapter>,
    /// SponsorBlock segments fetched at resolve (YouTube items only). Omitted when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sponsor_segments: Vec<SponsorSegment>,
    #[serde(default, flatten)]
    pub extra: HashMap<String, serde_json::Value>,
}

impl PlaylistItem {
    /// Provider's local media id for `local_file` items, if stamped.
    #[must_use]
    pub fn local_media_id(&self) -> Option<&str> {
        self.extra
            .get("localMediaId")
            .and_then(serde_json::Value::as_str)
    }

    /// Whether the item is a lazy remote item: still `resolving` with a
    /// source URL to resolve. Its first play must run the resolver; a local
    /// file waits for its provider instead (empty source URL), and a ready
    /// or failed item has nothing left to run.
    #[must_use]
    pub fn is_lazy_remote(&self) -> bool {
        self.ingest_status == "resolving" && !self.source_url.trim().is_empty()
    }

    /// Whether the resolver stamped this item as a live broadcast.
    #[must_use]
    pub fn is_live(&self) -> bool {
        self.extra
            .get("isLive")
            .and_then(serde_json::Value::as_bool)
            == Some(true)
    }

    /// Known item length in ms, if any: `durationSeconds` (preferred) or `durationMs`.
    /// Non-positive/non-finite reads as unknown — the same source the playback seek
    /// clamp, the `ended` rule, and the duration probe agree on.
    #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
    #[must_use] // guarded: finite positive ms within i64 range; `as` saturates.
    pub fn duration_ms(&self) -> Option<i64> {
        let seconds = self
            .extra
            .get("durationSeconds")
            .and_then(serde_json::Value::as_f64);
        let millis = self
            .extra
            .get("durationMs")
            .and_then(serde_json::Value::as_f64);
        let ms = match (seconds, millis) {
            (Some(s), _) if s.is_finite() && s > 0.0 => s * 1000.0,
            (_, Some(m)) if m.is_finite() && m > 0.0 => m,
            _ => return None,
        };
        if ms.is_finite() && ms > 0.0 && ms <= i64::MAX as f64 {
            Some(ms.floor() as i64)
        } else {
            None
        }
    }

    /// Resolver/player error stamped on the item, if any.
    #[must_use]
    pub fn ingest_error(&self) -> Option<&str> {
        self.extra
            .get("ingestError")
            .and_then(serde_json::Value::as_str)
    }
}

/// Loop mode for one scope (video or playlist); wire names: `off`/`once`/`always`.
/// @openapi
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LoopMode {
    #[default]
    Off,
    Once,
    Always,
}

/// Buffering wait: the room is held paused while a moderator or owner stalls.
/// Set only while `paused` is true; cleared on resume, play, or pause.
/// @openapi
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackWait {
    /// Server clock (ms) when the room started waiting.
    pub since_ms: i64,
    /// User ids the room is waiting for right now, sorted.
    pub viewers: Vec<String>,
    /// User ids whose stall hit the cap during this wait, sorted.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub capped: Vec<String>,
}

/// Notice that a wait ended with viewers still stalled past the cap.
/// @openapi
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StallNotice {
    /// User ids the room stopped waiting for.
    pub user_ids: Vec<String>,
    /// Server clock (ms) when the wait ended.
    pub at_ms: i64,
}

/// Playback anchor block of the room state.
/// @openapi
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Playback {
    pub paused: bool,
    pub playback_rate: f64,
    pub timeline_anchor_ms: i64,
    pub server_now_ms: i64,
    pub video_loop: LoopMode,
    /// Live seek-bar probe; `None` while nobody previews.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seek_preview: Option<SeekPreview>,
    /// Active buffering wait; `None` when the room is not waiting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait: Option<PlaybackWait>,
    /// Viewers whose current stall "Play anyway" released, keyed by user id
    /// with the `loadingSinceMs` of the released episode. A new stall (a new
    /// `loadingSinceMs`) waits again.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub waived: HashMap<String, i64>,
    /// Set when the last wait ended with viewers stalled past the cap.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stall_notice: Option<StallNotice>,
    /// SponsorBlock skip state of the current item; `None` until a segment is entered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sponsor: Option<Box<SponsorPlayback>>,
}

impl Default for Playback {
    fn default() -> Self {
        Self {
            paused: true,
            playback_rate: 1.0,
            timeline_anchor_ms: 0,
            server_now_ms: 0,
            video_loop: LoopMode::Off,
            seek_preview: None,
            wait: None,
            waived: HashMap::new(),
            stall_notice: None,
            sponsor: None,
        }
    }
}

/// One entry in the room's `participants` map (keyed by user id).
/// @openapi
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Participant {
    pub role: Role,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    /// Join time in unix millis; decides prune succession order.
    pub connected_at: i64,
    /// Presence write-back, flattened so snapshots keep the flat participant shape.
    #[serde(default, flatten)]
    pub presence: PresenceFields,
}

impl Participant {
    #[must_use]
    pub fn new(role: Role, connected_at: i64) -> Self {
        Self {
            role,
            username: None,
            connected_at,
            presence: PresenceFields::default(),
        }
    }
}

/// One action-log entry (no chat; filters only).
/// @openapi
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionLogEntry {
    pub action: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor_id: Option<String>,
    /// Unix millis when the entry was recorded.
    pub at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<serde_json::Value>,
}

impl ActionLogEntry {
    #[must_use]
    pub fn new(action: &str, actor_id: Option<&str>, at: i64) -> Self {
        Self {
            action: action.to_owned(),
            actor_id: actor_id.map(str::to_owned),
            at,
            detail: None,
        }
    }
}

/// Public room-security block: secrets persist server-side, never reach clients.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomSecurity {
    pub join_password_enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub join_password_updated_at: Option<i64>,
    pub admission_version: u64,
    pub default_join_role: Role,
    /// PHC-format argon2id hash of the join password. Server-side only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub join_password_hash: Option<String>,
    /// B64 salt the PHC hash was computed with (also embedded in the PHC
    /// string; stored separately for audit convenience). Server-side only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub join_password_salt: Option<String>,
}

impl Default for RoomSecurity {
    fn default() -> Self {
        Self {
            join_password_enabled: false,
            join_password_updated_at: None,
            admission_version: 1,
            default_join_role: Role::Guest,
            join_password_hash: None,
            join_password_salt: None,
        }
    }
}

/// The persisted room record (`room:{id}:state`, no TTL).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomState {
    pub room_id: String,
    /// Persisted owner; changed only via ownership transfer, never derived from presence.
    pub owner_id: String,
    pub owner_kind: OwnerKind,
    pub owner_updated_at: i64,
    /// Who created the room (audit); stable across ownership transfers.
    pub creator: Creator,
    /// Per-room YouTube IFrame override: `Some(on/off)` pins the
    /// room, `None` falls back to the `YOUTUBE_IFRAME_DEFAULT` server
    /// setting. Absent in stored records without the field (`serde(default)`
    /// backfills `None`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub youtube_iframe: Option<bool>,
    /// The room's SponsorBlock settings; `None` means the defaults (on, with
    /// [`SponsorMode::default_for`] per category).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sponsor_block: Option<SponsorBlockSettings>,
    /// Optional room display name: shown in the header and My
    /// rooms instead of the slug. The slug stays the room id, the URL, and
    /// the telemetry key. `None` (or absent in stored records without the
    /// field) falls back to the slug. Never logged or shipped to telemetry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    /// `true` for rooms created with a custom slug: they are never swept.
    /// Random-slug rooms are temporary. Absent in stored records without the
    /// field (`serde(default)` backfills `false`); [`is_permanent`] treats
    /// custom-slug records as permanent anyway.
    #[serde(default)]
    pub permanent: bool,
    /// Unix millis when the room last became empty: set when the last
    /// participant leaves (or at creation), cleared when someone joins.
    /// Absent in stored records without the field (`serde(default)`
    /// backfills `None`, which the sweeper treats as "unknown, keep").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub empty_since_ms: Option<i64>,
    pub playlist: Vec<PlaylistItem>,
    pub playback: Playback,
    pub participants: HashMap<String, Participant>,
    pub action_log: Vec<ActionLogEntry>,
    pub room_security: RoomSecurity,
    pub updated_at: i64,
    pub generation: u64,
    pub structural_revision: u64,
    /// CAS fencing counter: `0` for records stored before fencing (`serde(default)` backfills); bumped on
    /// every `bakawatch_realtime::room::store::room_state_update` write.
    #[serde(default)]
    pub revision: u64,
}

/// Effective YouTube IFrame playback for a room: the per-room
/// override wins when set, otherwise the `YOUTUBE_IFRAME_DEFAULT` server
/// setting applies.
#[must_use]
pub fn youtube_iframe_effective(state: &RoomState, default: bool) -> bool {
    state.youtube_iframe.unwrap_or(default)
}

/// Build a fresh room state: the creator is also the first owner.
#[must_use]
pub fn create_room_state(
    room_id: &str,
    owner_id: &str,
    owner_kind: OwnerKind,
    now_ms: i64,
) -> RoomState {
    RoomState {
        room_id: room_id.to_owned(),
        owner_id: owner_id.to_owned(),
        owner_kind,
        owner_updated_at: now_ms,
        creator: Creator {
            id: owner_id.to_owned(),
            kind: owner_kind,
        },
        youtube_iframe: None,
        sponsor_block: None,
        display_name: None,
        permanent: false,
        // Created with no participants: empty from the start.
        // The creator's join clears this through `add_participant`.
        empty_since_ms: Some(now_ms),
        playlist: Vec::new(),
        playback: Playback {
            server_now_ms: now_ms,
            ..Playback::default()
        },
        participants: HashMap::new(),
        action_log: Vec::new(),
        room_security: RoomSecurity::default(),
        updated_at: now_ms,
        generation: 1,
        structural_revision: 1,
        revision: 0,
    }
}
