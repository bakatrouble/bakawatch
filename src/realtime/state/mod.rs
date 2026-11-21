//! Persisted room state record and pure state helpers.
//!
//! Mirrors `PLAN.md` §4 (`room:{id}:state` JSON). All wire names are camelCase
//! via `serde(rename_all)`. Ownership transfer itself lives in
//! [`super::ownership`]; the helpers here never change owner fields.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use super::presence::{PresenceFields, SeekPreview};

/// Who owns a room: a logged-in user id, or an anonymous `userId` identity.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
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
    /// Immutable internal id (SYNC-186): Valkey keys and the SQL row use
    /// this; the public slug lives only in SQL and on the wire as `roomId`.
    /// Serialized as `id` so the persisted record holds no slug.
    pub id: String,
    /// Public slug (SYNC-186): in-memory only, never persisted (`skip`).
    /// Filled from the SQL slug index after loading the Valkey record;
    /// empty when the record was read without its slug (tests use the id
    /// as the slug). Wire builders prefer this, falling back to `id`.
    #[serde(skip, default)]
    pub slug: String,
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

/// Effective permanence (SYNC-186): the stored flag only. The record
/// holds no slug, so there is no custom-slug migration rule; new rooms set
/// the flag at creation (custom slugs permanent, random slugs temporary).
#[must_use]
pub fn is_permanent(state: &RoomState) -> bool {
    state.permanent
}

/// Public slug for the wire (SYNC-186): the in-memory `slug` when present,
/// else the internal id (tests and slug-less loads). Keeps every snapshot,
/// control, and capability event on the public `roomId` while the record
/// stays slug-free.
#[must_use]
pub fn public_slug(state: &RoomState) -> &str {
    if state.slug.is_empty() {
        &state.id
    } else {
        &state.slug
    }
}

/// Current unix time in millis, passed explicitly into the pure helpers by their callers.
#[must_use]
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis().min(i64::MAX as u128) as i64)
        .unwrap_or(0)
}

/// Build a fresh room state: the creator is also the first owner.
/// `id` is the immutable internal id; `slug` starts as the id (tests use
/// the id as the slug) and the caller overwrites it when they differ.
#[must_use]
pub fn create_room_state(
    id: &str,
    owner_id: &str,
    owner_kind: OwnerKind,
    now_ms: i64,
) -> RoomState {
    RoomState {
        id: id.to_owned(),
        slug: id.to_owned(),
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

#[cfg(test)]
mod tests;
