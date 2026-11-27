//! Flat S2C media events: relay reads.
//!
//! Preview/import views live in [`crate::shared::playlist::import`]. The
//! local-media relay reads stay here; realtime never builds them.

use serde::{Deserialize, Serialize};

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
