//! Flat S2C media events: preview/import results, relay reads, ABR replies,
//! and the forwarded P2P signal.
//!
//! Preview/import views live in [`bakasync_domain::import_views`] (SYNC-204
//! step 3) and are re-exported here. The local-media relay reads, ABR
//! replies, and P2P signal echoes stay here — realtime never builds them.

use serde::{Deserialize, Serialize};

use super::c2s_signal::SignalBody;

pub use bakasync_domain::import_views::{
    AddedItemView, EntryIssueView, ImportOutcome, ImportResultMessage, PreviewEntryView,
    PreviewResultMessage,
};

/// Ask the provider for `[start, end]` of a local file (L01, S2C).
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
    #[allow(clippy::too_many_arguments)]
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

/// ABR stored reply for a parent file (L03, S2C side of `local-media:ready`).
///
/// Sent to the publishing provider after the record is stored; the room
/// learns the new renditions through `room:snapshot` instead.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "local-media:ready"
pub struct LocalMediaReadyReplyMessage {
    /// Message name, fixed to `local-media:ready`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Room the media belongs to.
    pub room_id: String,
    /// Parent local media id the ABR record was stored on.
    pub local_media_id: String,
    /// Always `true`: the stored ABR record is ready.
    pub ready: bool,
}

impl LocalMediaReadyReplyMessage {
    /// Wire name of this message.
    pub const TYPE: &'static str = "local-media:ready";

    /// Build the stored-ABR reply for a parent file.
    #[must_use]
    pub fn new(room_id: &str, local_media_id: &str) -> Self {
        Self {
            msg_type: Self::TYPE.to_owned(),
            room_id: room_id.to_owned(),
            local_media_id: local_media_id.to_owned(),
            ready: true,
        }
    }
}

/// Forwarded P2P signal (L02, S2C side of `local-media:webrtc:signal`).
///
/// Rebuilt from the validated C2S fields with the sender as `fromUserId`;
/// unknown C2S fields are stripped. Delivered to the target user's sockets
/// only — never fanned out to the room.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "local-media:webrtc:signal"
pub struct LocalMediaSignalReceiveMessage {
    /// Message name, fixed to `local-media:webrtc:signal`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Room both peers share.
    pub room_id: String,
    /// Media the P2P session bootstraps.
    pub local_media_id: String,
    /// Signaling sender.
    pub from_user_id: String,
    /// Signal body: `type` (`offer`/`answer`/`ice`/`hangup`) plus
    /// `sdp`/`candidate`/`sdpMid`/`sdpMLineIndex`.
    pub signal: SignalBody,
}

impl LocalMediaSignalReceiveMessage {
    /// Wire name of this message.
    pub const TYPE: &'static str = "local-media:webrtc:signal";

    /// Build the forwarded signal echo from the validated C2S fields.
    #[must_use]
    pub fn new(
        room_id: &str,
        from_user_id: &str,
        local_media_id: &str,
        signal: SignalBody,
    ) -> Self {
        Self {
            msg_type: Self::TYPE.to_owned(),
            room_id: room_id.to_owned(),
            local_media_id: local_media_id.to_owned(),
            from_user_id: from_user_id.to_owned(),
            signal,
        }
    }
}
