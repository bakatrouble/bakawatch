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

/// Loop mode for one scope (video or playlist); wire names match the old app: `off`/`once`/`always`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LoopMode {
    #[default]
    Off,
    Once,
    Always,
}

/// Playback anchor block of the room state.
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

/// Current unix time in millis, passed explicitly into the pure helpers by their callers.
#[must_use]
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis().min(i64::MAX as u128) as i64)
        .unwrap_or(0)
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

/// Insert or replace a participant. Never touches owner fields.
pub fn add_participant(
    state: &mut RoomState,
    user_id: &str,
    participant: Participant,
    now_ms: i64,
) {
    state.participants.insert(user_id.to_owned(), participant);
    state.updated_at = now_ms;
}

/// Remove a participant. The persisted owner is left unchanged: ownership moves only via transfer.
pub fn remove_participant(
    state: &mut RoomState,
    user_id: &str,
    now_ms: i64,
) -> Option<Participant> {
    let removed = state.participants.remove(user_id);
    if removed.is_some() {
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
mod tests {
    use super::*;

    fn sample_state() -> RoomState {
        create_room_state("room-1", "owner-1", OwnerKind::User, 1_700_000_000_000)
    }

    #[test]
    fn create_sets_owner_creator_and_counters() {
        let s = sample_state();
        assert_eq!(s.owner_id, "owner-1");
        assert_eq!(s.owner_kind, OwnerKind::User);
        assert_eq!(s.creator.id, "owner-1");
        assert_eq!(s.creator.kind, OwnerKind::User);
        assert_eq!(s.generation, 1);
        assert_eq!(s.structural_revision, 1);
        assert!(s.playlist.is_empty());
        assert!(s.participants.is_empty());
        assert!(s.action_log.is_empty());
        assert_eq!(s.youtube_iframe, None, "override unset by default");
    }

    #[test]
    fn youtube_iframe_effective_prefers_override() {
        let mut s = sample_state();
        assert!(!youtube_iframe_effective(&s, false));
        assert!(youtube_iframe_effective(&s, true));
        s.youtube_iframe = Some(true);
        assert!(youtube_iframe_effective(&s, false));
        s.youtube_iframe = Some(false);
        assert!(!youtube_iframe_effective(&s, true));
    }

    #[test]
    fn action_log_is_bounded_oldest_first() {
        let mut s = sample_state();
        for i in 0..5 {
            append_action_log(&mut s, ActionLogEntry::new(&format!("e{i}"), None, i), 3);
        }
        let actions: Vec<&str> = s.action_log.iter().map(|e| e.action.as_str()).collect();
        assert_eq!(actions, vec!["e2", "e3", "e4"]);
    }

    #[test]
    fn add_remove_participant_leaves_owner_alone() {
        let mut s = sample_state();
        add_participant(&mut s, "owner-1", Participant::new(Role::Owner, 10), 11);
        add_participant(&mut s, "guest-1", Participant::new(Role::Guest, 12), 13);
        assert_eq!(s.participants.len(), 2);
        let removed = remove_participant(&mut s, "owner-1", 14);
        assert_eq!(removed.map(|p| p.role), Some(Role::Owner));
        assert_eq!(s.owner_id, "owner-1", "presence must not move ownership");
        assert_eq!(remove_participant(&mut s, "nobody", 15), None);
    }

    #[test]
    fn old_records_without_youtube_iframe_still_parse() {
        // Pre-SYNC-115 Valkey JSON has no youtubeIframe field.
        let json = serde_json::json!({
            "roomId": "room-1",
            "ownerId": "owner-1",
            "ownerKind": "user",
            "ownerUpdatedAt": 1,
            "creator": {"id": "owner-1", "kind": "user"},
            "playlist": [],
            "currentIndex": 0,
            "playback": {"paused": true, "playbackRate": 1.0, "timelineAnchorMs": 0,
                "serverNowMs": 0, "videoLoop": "off", "playlistLoop": "off"},
            "participants": {},
            "actionLog": [],
            "roomSecurity": {"joinPasswordEnabled": false, "admissionVersion": 1,
                "defaultJoinRole": "guest"},
            "updatedAt": 1,
            "generation": 1,
            "structuralRevision": 1,
            "revision": 0,
        });
        let state: RoomState = serde_json::from_value(json).expect("old record parses");
        assert_eq!(state.youtube_iframe, None);
    }

    #[test]
    fn json_round_trip_uses_camel_case_names() {
        let mut s = sample_state();
        s.owner_kind = OwnerKind::Anonymous;
        add_participant(
            &mut s,
            "u1",
            Participant {
                role: Role::Moderator,
                username: Some("mo".to_owned()),
                avatar_style: None,
                connected_at: 42,
                presence: PresenceFields::default(),
            },
            43,
        );
        append_action_log(
            &mut s,
            ActionLogEntry::new("room.created", Some("u1"), 44),
            500,
        );
        // Secret material serializes only when present (server-side Valkey
        // JSON); populate it here so the name assertions below hold.
        s.room_security.join_password_enabled = true;
        s.youtube_iframe = Some(true);
        s.room_security.join_password_updated_at = Some(45);
        s.room_security.join_password_hash = Some("$argon2id$v=19$test".to_owned());
        s.room_security.join_password_salt = Some("dGVzdA".to_owned());

        let json = serde_json::to_string(&s).expect("serialize room state");
        for name in [
            "roomId",
            "ownerId",
            "ownerKind",
            "ownerUpdatedAt",
            "creator",
            "playlist",
            "currentIndex",
            "playback",
            "paused",
            "playbackRate",
            "timelineAnchorMs",
            "serverNowMs",
            "videoLoop",
            "playlistLoop",
            "participants",
            "connectedAt",
            "actionLog",
            "actorId",
            "roomSecurity",
            "joinPasswordEnabled",
            "joinPasswordUpdatedAt",
            "admissionVersion",
            "defaultJoinRole",
            "joinPasswordHash",
            "joinPasswordSalt",
            "youtubeIframe",
            "updatedAt",
            "generation",
            "structuralRevision",
            "revision",
        ] {
            assert!(json.contains(&format!("\"{name}\"")), "missing {name}");
        }
        assert!(!json.contains("owner_id"), "snake_case leaked");

        let back: RoomState = serde_json::from_str(&json).expect("deserialize room state");
        assert_eq!(back, s);
    }
}
