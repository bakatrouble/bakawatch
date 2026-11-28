//! Server-to-client schemas: the typed server message union, one variant per
//! wire `type`, and the flat local-media read request.
//!
//! The wire stays exactly as the `s2c*` structs define (flat envelopes with a
//! `type` discriminator). Every emitter builds a [`ServerMessage`] variant through
//! its constructor and the transport serializes it with [`ServerMessage::into_text`],
//! so the emitted JSON matches the AsyncAPI schema by construction. Preview and import
//! views live in [`crate::shared::playlist`]; realtime never builds the relay reads.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::room::{Role, RoomState};
use crate::shared::room::snapshot::RoomSnapshotPayload;
use crate::shared::{
    AdmissionChangedMessage, PresenceBatchMessage, PresenceEntry, PreviewEntryView,
    PreviewResultMessage, RoomControlMessage, RoomDeletedMessage, RoomErrorMessage,
    RoomJoinRejectedMessage, RoomKickedMessage, RoomRenamedMessage, RoomSnapshotMessage,
    SessionCapabilitiesMessage, SessionClockMessage,
};

/// Every server-to-client message, one variant per wire `type`.
///
/// Each variant wraps the `s2c*` struct the AsyncAPI document is generated
/// from, so the schema and the emitted JSON share one definition.
#[derive(Clone, Debug, Serialize)]
#[serde(tag = "type")]
#[serde(rename_all = "camelCase")]
pub enum ServerMessage {
    /// Full room projection (join and every mutation).
    #[serde(rename = "room:snapshot")]
    RoomSnapshot(Box<RoomSnapshotMessage>),
    /// Structure-change notice (join/ticker and playback shapes).
    #[serde(rename = "room:control")]
    RoomControl(Box<RoomControlMessage>),
    /// The room is gone.
    #[serde(rename = "room:deleted")]
    RoomDeleted(RoomDeletedMessage),
    /// The room moved to a new slug (fanned out on the old slug).
    #[serde(rename = "room:renamed")]
    RoomRenamed(RoomRenamedMessage),
    /// The socket was removed from the room.
    #[serde(rename = "room:kicked")]
    RoomKicked(RoomKickedMessage),
    /// Join rejection with the wire reason.
    #[serde(rename = "room:join:rejected")]
    RoomJoinRejected(RoomJoinRejectedMessage),
    /// Admission public view changed.
    #[serde(rename = "room:admission:changed")]
    AdmissionChanged(AdmissionChangedMessage),
    /// Per-user capabilities for the joined user.
    #[serde(rename = "session:capabilities")]
    SessionCapabilities(SessionCapabilitiesMessage),
    /// Server clock report for one pong.
    #[serde(rename = "session:clock")]
    SessionClock(SessionClockMessage),
    /// Per-user clock batch.
    #[serde(rename = "presence:batch")]
    PresenceBatch(PresenceBatchMessage),
    /// Server-to-client room error.
    #[serde(rename = "room:error")]
    RoomError(RoomErrorMessage),
    /// Stored URL-probe result for one `playlist:preview`.
    #[serde(rename = "playlist:preview:result")]
    PreviewResult(PreviewResultMessage),
    /// Ask the provider for `[start, end]` of a local file.
    #[serde(rename = "local-media:read")]
    LocalMediaRead(LocalMediaReadMessage),
}

impl ServerMessage {
    /// Full room projection for `state`.
    #[must_use]
    pub fn room_snapshot(state: &RoomState, youtube_iframe_default: bool, permanent: bool) -> Self {
        Self::RoomSnapshot(Box::new(RoomSnapshotMessage::new(
            state.room_id.clone(),
            RoomSnapshotPayload::of(state, youtube_iframe_default, permanent),
        )))
    }

    /// Join/ticker `room:control` for `state`.
    #[must_use]
    pub fn room_control_structure(state: &RoomState) -> Self {
        Self::RoomControl(Box::new(RoomControlMessage::structure(state)))
    }

    /// Playback-mutation `room:control` for `state`.
    #[must_use]
    pub fn room_control_playback(state: &RoomState, server_wall_now_ms: i64) -> Self {
        Self::RoomControl(Box::new(RoomControlMessage::playback(
            state,
            server_wall_now_ms,
        )))
    }

    /// Room-gone notice for `room_id`.
    #[must_use]
    pub fn room_deleted(room_id: &str) -> Self {
        Self::RoomDeleted(RoomDeletedMessage::new(room_id))
    }

    /// Move notice from the old slug to the slug the room re-joins.
    #[must_use]
    pub fn room_renamed(old_room_id: &str, next_room_id: &str) -> Self {
        Self::RoomRenamed(RoomRenamedMessage::new(old_room_id, next_room_id))
    }

    /// Removal notice for `room_id` (sent to the removed user's sockets).
    #[must_use]
    pub fn room_kicked(room_id: &str) -> Self {
        Self::RoomKicked(RoomKickedMessage::new(room_id))
    }

    /// Join rejection for `reason`; `room_id` is null when unresolved.
    #[must_use]
    pub fn join_rejected(reason: &str, room_id: Option<&str>) -> Self {
        Self::RoomJoinRejected(RoomJoinRejectedMessage::new(reason, room_id))
    }

    /// Admission-change notice from `state` (public view only).
    #[must_use]
    pub fn admission_changed(state: &RoomState) -> Self {
        Self::AdmissionChanged(AdmissionChangedMessage::from(state))
    }

    /// Capabilities for `user_id`; `viewer_token` rides along for local-file
    /// rooms only.
    #[must_use]
    pub fn capabilities(
        room_id: &str,
        user_id: &str,
        role: Role,
        viewer_token: Option<&str>,
    ) -> Self {
        Self::SessionCapabilities(SessionCapabilitiesMessage::new(
            room_id,
            user_id,
            role,
            viewer_token,
        ))
    }

    /// Clock report for one pong.
    #[must_use]
    pub fn session_clock(server_now_ms: u64, rtt_ms: u64) -> Self {
        Self::SessionClock(SessionClockMessage::new(server_now_ms, rtt_ms))
    }

    /// Presence batch for `room_id`.
    #[must_use]
    pub fn presence_batch(room_id: &str, entries: Vec<PresenceEntry>) -> Self {
        Self::PresenceBatch(PresenceBatchMessage::new(room_id, entries))
    }

    /// `room:error` for `code`; `retry_after_ms` rides along on
    /// `rate_limited` only.
    #[must_use]
    pub fn room_error(code: &str, retry_after_ms: Option<u64>) -> Self {
        Self::RoomError(RoomErrorMessage::new(code, retry_after_ms))
    }

    /// `room:error` for `code` with a failure `reason`.
    #[must_use]
    pub fn room_error_with_reason(code: &str, reason: &str) -> Self {
        Self::RoomError(RoomErrorMessage::with_reason(code, reason))
    }

    /// Stored probe result for `preview_id`.
    #[must_use]
    pub fn preview_result(
        preview_id: String,
        truncated: bool,
        total_count: usize,
        entries: Vec<PreviewEntryView>,
    ) -> Self {
        Self::PreviewResult(PreviewResultMessage::new(
            preview_id,
            truncated,
            total_count,
            entries,
        ))
    }

    // S2C `local-media:read`: ask the provider for `[start, end]` (inclusive).
    // `targetUserId` addresses the owner's socket; other members ignore it.
    // The media crate sends it to the owner; tests use an empty target.
    //
    /// @channel /api/ws
    /// Read a byte range of a provider-held file.
    /// Answered with the requested chunk or an error.
    /// @tag local-media
    /// @receive LocalMediaRead: $LocalMediaReadMessage
    /// @openapi message LocalMediaRead
    /// name: local-media:read
    #[must_use]
    pub fn local_media_read(
        room_id: &str,
        request_id: &str,
        target_user_id: &str,
        local_media_id: &str,
        start: u64,
        end: u64,
    ) -> Self {
        Self::LocalMediaRead(LocalMediaReadMessage::new(
            room_id,
            request_id,
            target_user_id,
            local_media_id,
            start,
            end,
        ))
    }

    /// Wire message type.
    #[must_use]
    pub fn message_type(&self) -> &'static str {
        match self {
            Self::RoomSnapshot(_) => RoomSnapshotMessage::TYPE,
            Self::RoomControl(_) => RoomControlMessage::TYPE,
            Self::RoomDeleted(_) => RoomDeletedMessage::TYPE,
            Self::RoomRenamed(_) => RoomRenamedMessage::TYPE,
            Self::RoomKicked(_) => RoomKickedMessage::TYPE,
            Self::RoomJoinRejected(_) => RoomJoinRejectedMessage::TYPE,
            Self::AdmissionChanged(_) => AdmissionChangedMessage::TYPE,
            Self::SessionCapabilities(_) => SessionCapabilitiesMessage::TYPE,
            Self::SessionClock(_) => SessionClockMessage::TYPE,
            Self::PresenceBatch(_) => PresenceBatchMessage::TYPE,
            Self::RoomError(_) => RoomErrorMessage::TYPE,
            Self::PreviewResult(_) => PreviewResultMessage::TYPE,
            Self::LocalMediaRead(_) => LocalMediaReadMessage::TYPE,
        }
    }

    /// Room the message belongs to, when it carries one.
    #[must_use]
    #[allow(
        clippy::match_same_arms,
        reason = "arms destructure different message types; bodies coincide because every message carries `room_id`."
    )]
    pub fn room_id(&self) -> Option<&str> {
        match self {
            Self::RoomSnapshot(msg) => Some(msg.room_id.as_str()),
            Self::RoomControl(msg) => Some(msg.room_id.as_str()),
            Self::RoomDeleted(msg) => Some(msg.room_id.as_str()),
            Self::RoomRenamed(msg) => Some(msg.room_id.as_str()),
            Self::RoomKicked(msg) => Some(msg.room_id.as_str()),
            Self::AdmissionChanged(msg) => Some(msg.room_id.as_str()),
            Self::SessionCapabilities(msg) => Some(msg.room_id.as_str()),
            Self::PresenceBatch(msg) => Some(msg.room_id.as_str()),
            Self::LocalMediaRead(msg) => Some(msg.room_id.as_str()),
            Self::RoomJoinRejected(_)
            | Self::SessionClock(_)
            | Self::RoomError(_)
            | Self::PreviewResult(_) => None,
        }
    }

    /// Serialize the variant to its wire JSON value.
    #[must_use]
    pub fn into_value(self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }

    /// Serialize the variant to its wire JSON text frame.
    #[must_use]
    pub fn into_text(self) -> String {
        self.into_value().to_string()
    }
}

/// Ask the provider for `[start, end]` of a local file (S2C).
///
/// `targetUserId` addresses the owner's socket; other members ignore it.
/// Fully flat: no nested `payload` object.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "local-media:read"
pub struct LocalMediaReadMessage {
    /// Message name, fixed to `local-media:read`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Room the read belongs to.
    pub room_id: String,
    /// Parked read this addresses; doubles as the `requestId` dedupe id.
    pub request_id: String,
    /// Owner socket this targets.
    pub target_user_id: String,
    /// Provider's local media id.
    pub local_media_id: String,
    /// First byte wanted (inclusive).
    pub start: u64,
    /// Last byte wanted (inclusive).
    pub end: u64,
}

impl LocalMediaReadMessage {
    /// Wire name of this message.
    pub const TYPE: &'static str = "local-media:read";

    /// Build the byte-range read for `target_user_id`'s sockets.
    #[must_use]
    #[allow(
        clippy::too_many_arguments,
        reason = "wire constructor takes one argument per wire field"
    )]
    pub fn new(
        room_id: &str,
        request_id: &str,
        target_user_id: &str,
        local_media_id: &str,
        start: u64,
        end: u64,
    ) -> Self {
        Self {
            msg_type: Self::TYPE.to_owned(),
            room_id: room_id.to_owned(),
            request_id: request_id.to_owned(),
            target_user_id: target_user_id.to_owned(),
            local_media_id: local_media_id.to_owned(),
            start,
            end,
        }
    }
}
