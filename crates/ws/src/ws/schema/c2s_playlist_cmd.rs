//! Typed C2S playlist command union: decode the flat envelope into one of
//! the five socket-kept `playlist:*` message structs.
//!
//! Thin re-export of [`bakasync_domain::playlist_msg`] (SYNC-204 step 3) for
//! the command enum and the envelope decode; the typed-message conversion
//! stays here — it needs the [`ClientMessage`] union.

use super::c2s::ClientMessage;

pub use bakasync_domain::playlist_msg::{PlaylistCommand, decode_playlist_command};

/// Build one playlist command from its already-parsed typed message: no
/// re-decode. `Err` is the wire-shaped decode failure the caller maps to
/// `invalid_payload`.
pub fn command_from_message(msg: &ClientMessage) -> Result<PlaylistCommand, serde_json::Error> {
    match msg {
        ClientMessage::PlaylistSelect(inner) => Ok(PlaylistCommand::Select(inner.clone())),
        ClientMessage::PlaylistAdvance(inner) => Ok(PlaylistCommand::Advance(inner.clone())),
        ClientMessage::PlaylistItemError(inner) => Ok(PlaylistCommand::ItemError(inner.clone())),
        ClientMessage::PlaylistItemDuration(inner) => {
            Ok(PlaylistCommand::ItemDuration(inner.clone()))
        }
        ClientMessage::PlaylistItemTitle(inner) => Ok(PlaylistCommand::ItemTitle(inner.clone())),
        _ => Err(serde::de::Error::custom("not a playlist command")),
    }
}
