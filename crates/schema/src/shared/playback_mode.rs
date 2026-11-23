//! Playback mode on the wire: how a resolved source is played.

use serde::Serialize;

/// How the source is expected to play.
/// @openapi
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PlaybackMode {
    /// Browser fetches the source URLs itself.
    Direct,
    /// Browser must go through our relay; T20 mints the proxy tokens.
    Relay,
}
