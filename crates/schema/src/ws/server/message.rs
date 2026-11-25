//! Typed server-to-client union: one variant per server message.
//!
//! The wire stays exactly as the `s2c*` structs define (flat envelopes with
//! a `type` discriminator): every emitter builds a [`ServerMessage`] variant
//! through its constructor and serializes it with [`ServerMessage::into_value`],
//! so the JSON the server sends matches the AsyncAPI schema by construction
//! instead of an ad hoc `json!` literal. The per-variant `@receive` channel
//! blocks in [`crate::ws::channels`] keep one AsyncAPI operation per message.
//!
//! The enum is serialize-only on purpose: the inner structs own the `type`
//! field the AsyncAPI document pins with `const`, so a tagged round-trip
//! would erase it on decode. Classification of already-built values keeps
//! going through the individual structs (see `ws::inbound::join`).

use serde::Serialize;
use serde_json::Value;

use crate::room::{Role, RoomState};
use crate::shared::room::snapshot::snapshot_payload;
use crate::shared::{
    AdmissionChangedMessage, RoomDeletedMessage, RoomErrorMessage, RoomJoinRejectedMessage,
    RoomKickedMessage, SessionCapabilitiesMessage, SessionClockMessage,
};
use crate::shared::{
    PresenceBatchMessage, PresenceEntry, RoomControlMessage, RoomSnapshotMessage,
    RoomSnapshotPayload,
};
use crate::shared::{PreviewEntryView, PreviewResultMessage};
use crate::ws::SignalBody;
use crate::ws::{
    LocalMediaReadMessage, LocalMediaReadyReplyMessage, LocalMediaSignalReceiveMessage,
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
    RoomControl(RoomControlMessage),
    /// The room is gone.
    #[serde(rename = "room:deleted")]
    RoomDeleted(RoomDeletedMessage),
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
    /// ABR stored reply for a parent file.
    #[serde(rename = "local-media:ready")]
    LocalMediaReadyReply(LocalMediaReadyReplyMessage),
    /// Forwarded P2P signal from the peer.
    #[serde(rename = "local-media:webrtc:signal")]
    LocalMediaSignalReceive(LocalMediaSignalReceiveMessage),
}

impl ServerMessage {
    /// Full room projection for `state`.
    #[must_use]
    pub fn room_snapshot(state: &RoomState, youtube_iframe_default: bool, permanent: bool) -> Self {
        Self::RoomSnapshot(Box::new(RoomSnapshotMessage::new(
            state.room_id.clone(),
            snapshot_payload(state, youtube_iframe_default, permanent),
        )))
    }

    /// `room:snapshot` from an already-built projection.
    #[must_use]
    pub fn room_snapshot_with(room_id: String, payload: RoomSnapshotPayload) -> Self {
        Self::RoomSnapshot(Box::new(RoomSnapshotMessage::new(room_id, payload)))
    }

    /// Join/ticker `room:control` for `state`.
    #[must_use]
    pub fn room_control_structure(state: &RoomState) -> Self {
        Self::RoomControl(RoomControlMessage::structure(state))
    }

    /// Playback-mutation `room:control` for `state`.
    #[must_use]
    pub fn room_control_playback(state: &RoomState, server_wall_now_ms: i64) -> Self {
        Self::RoomControl(RoomControlMessage::playback(state, server_wall_now_ms))
    }

    /// Room-gone notice for `room_id`.
    #[must_use]
    pub fn room_deleted(room_id: &str) -> Self {
        Self::RoomDeleted(RoomDeletedMessage::new(room_id))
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
        Self::AdmissionChanged(AdmissionChangedMessage::of(state))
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

    /// Byte-range read addressed to `target_user_id`'s sockets.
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

    // Stored-ABR reply for a parent file.
    //
    /// @channel /api/ws
    /// Receive a local-file readiness reply.
    /// Confirms the provider registered the announced file.
    /// @tag local-media
    /// @receive LocalMediaReadyReply: $LocalMediaReadyReplyMessage
    /// @openapi message LocalMediaReadyReply
    /// name: local-media:ready
    #[must_use]
    pub fn local_media_ready_reply(room_id: &str, local_media_id: &str) -> Self {
        Self::LocalMediaReadyReply(LocalMediaReadyReplyMessage::new(room_id, local_media_id))
    }

    /// Forwarded P2P signal from `from_user_id`.
    #[must_use]
    pub fn local_media_signal_receive(
        room_id: &str,
        from_user_id: &str,
        local_media_id: &str,
        signal: SignalBody,
    ) -> Self {
        Self::LocalMediaSignalReceive(LocalMediaSignalReceiveMessage::new(
            room_id,
            from_user_id,
            local_media_id,
            signal,
        ))
    }

    /// Wire message type.
    #[must_use]
    pub fn message_type(&self) -> &'static str {
        match self {
            Self::RoomSnapshot(_) => RoomSnapshotMessage::TYPE,
            Self::RoomControl(_) => RoomControlMessage::TYPE,
            Self::RoomDeleted(_) => RoomDeletedMessage::TYPE,
            Self::RoomKicked(_) => RoomKickedMessage::TYPE,
            Self::RoomJoinRejected(_) => RoomJoinRejectedMessage::TYPE,
            Self::AdmissionChanged(_) => AdmissionChangedMessage::TYPE,
            Self::SessionCapabilities(_) => SessionCapabilitiesMessage::TYPE,
            Self::SessionClock(_) => SessionClockMessage::TYPE,
            Self::PresenceBatch(_) => PresenceBatchMessage::TYPE,
            Self::RoomError(_) => RoomErrorMessage::TYPE,
            Self::PreviewResult(_) => PreviewResultMessage::TYPE,
            Self::LocalMediaRead(_) => LocalMediaReadMessage::TYPE,
            Self::LocalMediaReadyReply(_) => LocalMediaReadyReplyMessage::TYPE,
            Self::LocalMediaSignalReceive(_) => LocalMediaSignalReceiveMessage::TYPE,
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
            Self::RoomKicked(msg) => Some(msg.room_id.as_str()),
            Self::AdmissionChanged(msg) => Some(msg.room_id.as_str()),
            Self::SessionCapabilities(msg) => Some(msg.room_id.as_str()),
            Self::PresenceBatch(msg) => Some(msg.room_id.as_str()),
            Self::LocalMediaRead(msg) => Some(msg.room_id.as_str()),
            Self::LocalMediaReadyReply(msg) => Some(msg.room_id.as_str()),
            Self::LocalMediaSignalReceive(msg) => Some(msg.room_id.as_str()),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_variant_reports_its_wire_type() {
        let state =
            crate::room::create_room_state("room-1", "owner-1", crate::room::OwnerKind::User, 100);
        let messages = [
            ServerMessage::room_snapshot(&state, false, false),
            ServerMessage::room_control_structure(&state),
            ServerMessage::room_control_playback(&state, 101),
            ServerMessage::room_deleted("room-1"),
            ServerMessage::room_kicked("room-1"),
            ServerMessage::join_rejected("slug_taken", Some("room-1")),
            ServerMessage::admission_changed(&state),
            ServerMessage::capabilities("room-1", "u1", Role::Guest, None),
            ServerMessage::session_clock(1_700_000_000_000, 42),
            ServerMessage::presence_batch("room-1", Vec::new()),
            ServerMessage::room_error("invalid_payload", None),
            ServerMessage::room_error_with_reason("resolve_failed", "boom"),
            ServerMessage::preview_result("p1".to_owned(), false, 0, Vec::new()),
            ServerMessage::local_media_read("room-1", "q1", "owner-1", "m1", 0, 99),
            ServerMessage::local_media_ready_reply("room-1", "m1"),
            ServerMessage::local_media_signal_receive(
                "room-1",
                "u1",
                "m1",
                SignalBody {
                    signal_type: crate::ws::SignalType::Offer,
                    sdp: Some("v=0".to_owned()),
                    candidate: None,
                    sdp_mid: None,
                    sdp_mline_index: None,
                },
            ),
        ];
        let expected = [
            "room:snapshot",
            "room:control",
            "room:control",
            "room:deleted",
            "room:kicked",
            "room:join:rejected",
            "room:admission:changed",
            "session:capabilities",
            "session:clock",
            "presence:batch",
            "room:error",
            "room:error",
            "playlist:preview:result",
            "local-media:read",
            "local-media:ready",
            "local-media:webrtc:signal",
        ];
        assert_eq!(messages.len(), expected.len());
        for (message, want) in messages.into_iter().zip(expected) {
            assert_eq!(message.message_type(), want);
            let value = message.into_value();
            assert_eq!(value["type"], want, "wire type for {want}");
        }
    }

    #[test]
    fn room_id_accessor_matches_envelope() {
        let state =
            crate::room::create_room_state("room-9", "owner-1", crate::room::OwnerKind::User, 100);
        assert_eq!(
            ServerMessage::room_snapshot(&state, false, false).room_id(),
            Some("room-9")
        );
        assert_eq!(
            ServerMessage::room_deleted("room-9").room_id(),
            Some("room-9")
        );
        assert_eq!(
            ServerMessage::join_rejected("slug_taken", None).room_id(),
            None
        );
        assert_eq!(ServerMessage::session_clock(1, 2).room_id(), None);
        assert_eq!(ServerMessage::room_error("internal", None).room_id(), None);
    }
}
