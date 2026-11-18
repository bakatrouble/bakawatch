//! Legacy spike payloads, retained for the `export_asyncapi_rust` evaluation
//! example only.
//!
//! These model the four spike messages with a nested `payload` object, which
//! does NOT match the flat wire envelope (`PLAN.md` §2.3); new code must use
//! the flat message structs in the sibling modules instead. They stay so the
//! eval example keeps compiling with no behaviour change.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Wire envelope shared by the legacy spike messages only.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct WsEnvelope<T: JsonSchema> {
    /// Message name, e.g. `room:join`. Fixed per message schema.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Client-supplied id used for `requestId` dedupe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    /// Sender identity, when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_user_id: Option<String>,
    /// Message body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payload: Option<T>,
}

/// Which surface a socket joined as (PLAN §2.3 `room:join`).
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum SessionKind {
    /// Main room page.
    #[default]
    Room,
    /// Display endpoint (`/player`).
    Player,
    /// Phone remote (`/control`).
    Control,
    /// Chromeless embed (`/embed`).
    Embed,
}

/// `room:join` payload (C2S). A new roomId performs room creation (§2.8).
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RoomJoinPayload {
    /// Room slug being joined (or claimed).
    pub room_id: String,
    /// Anonymous identity handle; absent for logged-in session-cookie users.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_id: Option<String>,
    /// Anonymous identity secret (server stores only a hash).
    pub user_secret: String,
    /// Room join password, when the room has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub join_password: Option<String>,
    /// Display name for anonymous users.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    /// Avatar style key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar_style: Option<String>,
    /// Surface joining.
    #[serde(default)]
    pub session_kind: SessionKind,
    /// Seed media URL for new rooms (stripped after join).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initial_media_url: Option<String>,
    /// Skip the daily-defaults seed for new rooms.
    #[serde(default)]
    pub skip_default_media: bool,
}

/// Room role gating mutations (PLAN §2.4).
#[derive(Clone, Copy, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum RoomRole {
    Owner,
    Moderator,
    Guest,
}

/// One participant as seen in `room:snapshot`.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ParticipantView {
    pub user_id: String,
    pub role: RoomRole,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
}

/// Source of a playlist item's bytes (PLAN §2.4).
#[derive(Clone, Copy, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    RemoteUrl,
    LocalFile,
}

/// How a playlist item is delivered.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum PlaybackMode {
    Direct,
    Relay,
}

/// Resolve state of a playlist item.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum IngestStatus {
    Ready,
    Resolving,
    Error,
}

/// One playlist item as seen in `room:snapshot` (abridged for the spike).
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistItemView {
    pub id: String,
    pub name: String,
    pub source_kind: SourceKind,
    pub playback_mode: PlaybackMode,
    pub ingest_status: IngestStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_live: Option<bool>,
}

/// `room:snapshot` payload (S2C, ~100 ms structure cadence).
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RoomSnapshotPayload {
    pub room_id: String,
    /// Monotonic structure revision.
    pub revision: u64,
    pub participants: Vec<ParticipantView>,
    pub playlist: Vec<PlaylistItemView>,
}

/// One per-user clock entry in `presence:batch`.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PresenceEntry {
    pub user_id: String,
    pub paused: bool,
    pub current_time_ms: u64,
    #[serde(default)]
    pub loading: bool,
}

/// `presence:batch` payload (S2C, ~250 ms clocks).
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PresenceBatchPayload {
    pub room_id: String,
    pub server_time_ms: u64,
    pub entries: Vec<PresenceEntry>,
}

/// `room:error` payload (S2C). `code` includes `create_forbidden`,
/// `slug_taken`, `slug_invalid`, and `playlist_limit` (PLAN §2.3).
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RoomErrorPayload {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room_id: Option<String>,
    pub code: String,
    pub message: String,
}

/// Full `room:join` frame (legacy envelope + payload).
pub type RoomJoinMessage = WsEnvelope<RoomJoinPayload>;
/// Full `room:snapshot` frame (legacy envelope + payload).
pub type RoomSnapshotMessage = WsEnvelope<RoomSnapshotPayload>;
/// Full `presence:batch` frame (legacy envelope + payload).
pub type PresenceBatchMessage = WsEnvelope<PresenceBatchPayload>;
/// Full `room:error` frame (legacy envelope + payload).
pub type RoomErrorMessage = WsEnvelope<RoomErrorPayload>;
