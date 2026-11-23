//! Flat C2S P2P signaling messages (L02).
//!
//! Signaling is never gated so a guest viewer can offer/answer the provider.
//! The same wire name travels S2C as the forwarded echo
//! ([`super::s2c_media::LocalMediaSignalReceiveMessage`]); unknown C2S fields
//! are stripped when the echo is rebuilt.

use serde::{Deserialize, Serialize};

use crate::ws::envelope::Envelope;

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
    /// ICE media index, 0–64. The wire name keeps the `MLine`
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
    #[serde(rename = "type", default)]
    pub msg_type: String,
    /// Shared envelope (`requestId`, `roomId`, `sourceUserId`).
    #[serde(flatten)]
    pub envelope: Envelope,
    /// Media the P2P session bootstraps.
    pub local_media_id: String,
    /// Receiving participant (must be in the same room).
    pub target_user_id: String,
    /// Signal body: `type` (`offer`/`answer`/`ice`/`hangup`) plus
    /// `sdp`/`candidate`/`sdpMid`/`sdpMLineIndex`.
    pub signal: SignalBody,
}

/// The four signal kinds (`schemas.ts`: offer | answer | ice | hangup).
/// @openapi
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SignalType {
    Offer,
    Answer,
    Ice,
    Hangup,
}
