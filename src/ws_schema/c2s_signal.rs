//! Flat C2S P2P signaling messages (L02, PLAN §2.3, §2.6, §2.7).
//!
//! Signaling is never gated so a guest viewer can offer/answer the provider.
//! The same wire name travels S2C as the forwarded echo
//! ([`super::s2c_media::LocalMediaSignalReceiveMessage`]); unknown C2S fields
//! are stripped when the echo is rebuilt.

use serde::{Deserialize, Serialize};

use super::opt_string_lenient;
use crate::ws::signal::SignalType;

/// P2P signal body: `type` (`offer`/`answer`/`ice`/`hangup`) plus the
/// `sdp`/`candidate`/`sdpMid`/`sdpMLineIndex` detail. Bounds are enforced by
/// the signal handler after decoding.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct SignalBody {
    /// Signal kind: `offer`, `answer`, `ice`, or `hangup`.
    #[serde(rename = "type")]
    pub signal_type: SignalType,
    /// SDP blob, at most 256 KiB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sdp: Option<String>,
    /// ICE candidate, at most 8 KiB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub candidate: Option<String>,
    /// ICE media id, at most 64 chars.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sdp_mid: Option<String>,
    /// ICE media index, 0–64. The wire name keeps the legacy `MLine`
    /// capitalization, which is not standard camelCase.
    #[serde(
        default,
        rename = "sdpMLineIndex",
        skip_serializing_if = "Option::is_none"
    )]
    pub sdp_mline_index: Option<i64>,
}

/// P2P WebRTC signal, canonical name (L02, C2S side).
///
/// Validated and forwarded to the target user's socket only; the sender gets
/// a reply solely on rejection. Never gated, so guests can offer/answer.
/// The same wire name travels S2C as the forwarded echo (see
/// `LocalMediaSignalReceiveMessage`).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "local-media:webrtc:signal"
pub struct LocalMediaSignalMessage {
    /// Message name, fixed to `local-media:webrtc:signal`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Client-supplied id used for `requestId` dedupe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    /// Sender identity, when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_user_id: Option<String>,
    /// Room id; falls back to the socket's joined room when absent. A
    /// wrongly typed value reads as absent (the room lookup ignores it),
    /// like the old field reads did.
    #[serde(
        default,
        deserialize_with = "opt_string_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub room_id: Option<String>,
    /// Media the P2P session bootstraps.
    pub local_media_id: String,
    /// Receiving participant (must be in the same room).
    pub target_user_id: String,
    /// Signal body: `type` (`offer`/`answer`/`ice`/`hangup`) plus
    /// `sdp`/`candidate`/`sdpMid`/`sdpMLineIndex`.
    pub signal: SignalBody,
}

/// P2P WebRTC signal, legacy bare name (L02, C2S only).
///
/// Accepted like the canonical name; the S2C echo always uses the canonical
/// `local-media:webrtc:signal` name.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
/// properties:
///   type:
///     const: "webrtc:signal"
pub struct WebrtcSignalLegacyMessage {
    /// Message name, fixed to `webrtc:signal`.
    #[serde(rename = "type")]
    pub msg_type: String,
    /// Client-supplied id used for `requestId` dedupe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    /// Sender identity, when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_user_id: Option<String>,
    /// Room id; falls back to the socket's joined room when absent. A
    /// wrongly typed value reads as absent (the room lookup ignores it),
    /// like the old field reads did.
    #[serde(
        default,
        deserialize_with = "opt_string_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub room_id: Option<String>,
    /// Media the P2P session bootstraps.
    pub local_media_id: String,
    /// Receiving participant (must be in the same room).
    pub target_user_id: String,
    /// Signal body: `type` (`offer`/`answer`/`ice`/`hangup`) plus
    /// `sdp`/`candidate`/`sdpMid`/`sdpMLineIndex`.
    pub signal: SignalBody,
}
