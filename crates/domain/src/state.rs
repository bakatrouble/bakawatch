//! Persisted room state record and pure state helpers.
//!
//! Mirrors `PLAN.md` §4 (`room:{id}:state` JSON). All wire names are camelCase
//! via `serde(rename_all)`. Ownership transfer itself lives in
//! [`crate::ownership`]; the helpers here never change owner fields.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::presence::{PresenceFields, SeekPreview};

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

/// Room role: owner/moderator may mutate, guest may not (§2.4); security ops stay owner-only.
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

/// One playlist entry. Core fields from §2.4; anything future milestones add rides along in `extra`.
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
    pub playlist_loop: LoopMode,
    /// Live seek-bar probe; `None` while nobody previews (SYNC-95).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seek_preview: Option<SeekPreview>,
}

impl Default for Playback {
    fn default() -> Self {
        Self {
            paused: true,
            playback_rate: 1.0,
            timeline_anchor_ms: 0,
            server_now_ms: 0,
            video_loop: LoopMode::Off,
            playlist_loop: LoopMode::Off,
            seek_preview: None,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar_style: Option<String>,
    /// Join time in unix millis; decides prune succession order (§2.4).
    pub connected_at: i64,
    /// Presence write-back (SYNC-94/96), flattened so snapshots keep the flat participant shape.
    #[serde(default, flatten)]
    pub presence: PresenceFields,
}

impl Participant {
    #[must_use]
    pub fn new(role: Role, connected_at: i64) -> Self {
        Self {
            role,
            username: None,
            avatar_style: None,
            connected_at,
            presence: PresenceFields::default(),
        }
    }
}

/// One action-log entry (no chat; filters only, §2.4).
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

/// Public room-security block (§2.4): secrets persist server-side, never reach clients.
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
    /// Per-room YouTube IFrame override (SYNC-115): `Some(on/off)` pins the
    /// room, `None` falls back to the `YOUTUBE_IFRAME_DEFAULT` server
    /// setting. Absent in older records (`serde(default)` backfills `None`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub youtube_iframe: Option<bool>,
    /// Optional room display name (SYNC-150): shown in the header and My
    /// rooms instead of the slug. The slug stays the room id, the URL, and
    /// the telemetry key. `None` (or absent in older records) falls back to
    /// the slug. Never logged or shipped to telemetry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    /// `true` for rooms created with a custom slug (SYNC-160): they are
    /// never swept. Random-slug rooms are temporary. Absent in older
    /// records (`serde(default)` backfills `false`); the migration rule in
    /// [`is_permanent`] treats custom-slug records as permanent anyway.
    #[serde(default)]
    pub permanent: bool,
    /// Unix millis when the room last became empty (SYNC-160): set when the
    /// last participant leaves (or at creation, which has no participants),
    /// cleared when someone joins. Absent in older records (`serde(default)`
    /// backfills `None`, which the sweeper treats as "unknown, keep").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub empty_since_ms: Option<i64>,
    pub playlist: Vec<PlaylistItem>,
    pub current_index: usize,
    pub playback: Playback,
    pub participants: HashMap<String, Participant>,
    pub action_log: Vec<ActionLogEntry>,
    pub room_security: RoomSecurity,
    pub updated_at: i64,
    pub generation: u64,
    pub structural_revision: u64,
    /// CAS fencing counter: `0` for pre-fencing records (`serde(default)` backfills); bumped on
    /// every [`room_state_update`](super::store::room_state_update) write.
    #[serde(default)]
    pub revision: u64,
}

/// Effective YouTube IFrame playback for a room (SYNC-115): the per-room
/// override wins when set, otherwise the `YOUTUBE_IFRAME_DEFAULT` server
/// setting applies.
#[must_use]
pub fn youtube_iframe_effective(state: &RoomState, default: bool) -> bool {
    state.youtube_iframe.unwrap_or(default)
}

/// Effective permanence (SYNC-160 migration): the stored flag, or a
/// custom (non-random-petname) slug. Old records predate the flag and parse
/// it as `false`, so custom-slug rooms stay permanent without a rewrite;
/// only random-shaped slugs rely on the flag.
#[must_use]
pub fn is_permanent(state: &RoomState) -> bool {
    state.permanent || !crate::slugs::looks_like_random_slug(&state.room_id)
}

/// Current unix time in millis, passed explicitly into the pure helpers by their callers.
#[allow(clippy::cast_possible_truncation)]
#[must_use] // clamped to i64 range before the cast; `as` saturates.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis().min(i64::MAX as u128) as i64)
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
        display_name: None,
        permanent: false,
        // Created with no participants: empty from the start (SYNC-160).
        // The creator's join clears this through `add_participant`.
        empty_since_ms: Some(now_ms),
        playlist: Vec::new(),
        current_index: 0,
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

/// Insert or replace a participant. Never touches owner fields. Someone
/// joined, so the room is not empty (SYNC-160 clears `empty_since_ms`).
pub fn add_participant(
    state: &mut RoomState,
    user_id: &str,
    participant: Participant,
    now_ms: i64,
) {
    state.participants.insert(user_id.to_owned(), participant);
    state.empty_since_ms = None;
    state.updated_at = now_ms;
}

/// Remove a participant. The persisted owner is left unchanged: ownership moves only via transfer.
/// When the last participant leaves, the room becomes empty (SYNC-160 stamps `empty_since_ms`).
pub fn remove_participant(
    state: &mut RoomState,
    user_id: &str,
    now_ms: i64,
) -> Option<Participant> {
    let removed = state.participants.remove(user_id);
    if removed.is_some() {
        if state.participants.is_empty() {
            state.empty_since_ms = Some(now_ms);
        }
        state.updated_at = now_ms;
    }
    removed
}

/// Push an action-log entry, dropping the oldest beyond `limit` (`0` keeps the log empty).
pub fn append_action_log(state: &mut RoomState, entry: ActionLogEntry, limit: usize) {
    state.action_log.push(entry);
    let excess = state.action_log.len().saturating_sub(limit);
    if excess > 0 {
        state.action_log.drain(..excess);
    }
}

/// Full state rides the pub/sub message only up to this JSON size (SYNC-112);
/// bigger rooms publish the revision alone and subscribers fetch with one GET.
pub const STATE_PUBLISH_MAX_BYTES: usize = 64 * 1024;

/// Encode a room-state pub/sub payload for `room:{id}:state` (SYNC-112):
/// `{"revision": N, "state": {...} | null}`. The state is inline when its
/// JSON fits [`STATE_PUBLISH_MAX_BYTES`], otherwise `null` (revision only).
/// Pure: moved from `bakasync::realtime::store` so storage can publish
/// without depending on realtime.
#[must_use]
pub fn state_publish_payload(state: &RoomState) -> String {
    let json = serde_json::to_string(state).unwrap_or_default();
    if json.len() <= STATE_PUBLISH_MAX_BYTES && !json.is_empty() {
        format!(r#"{{"revision":{},"state":{json}}}"#, state.revision)
    } else {
        format!(r#"{{"revision":{},"state":null}}"#, state.revision)
    }
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;
