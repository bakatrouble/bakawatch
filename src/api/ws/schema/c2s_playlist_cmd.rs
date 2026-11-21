//! Typed C2S playlist command union: decode the flat envelope into one of
//! the five socket-kept `playlist:*` message structs in
//! [`super::c2s_playlist`](crate::api::ws::schema::c2s_playlist).
//!
//! The user-driven mutations (add url, add local, reorder, rename, remove,
//! retry, import) moved to REST (`src/rest/playlist.rs`); their reducers
//! live in [`crate::realtime::playlist_cmd`],
//! [`crate::realtime::playlist_local`], and
//! [`crate::realtime::playlist_import`].

use super::c2s::ClientMessage;
use super::c2s_playlist::{
    PlaylistAdvanceMessage, PlaylistItemDurationMessage, PlaylistItemErrorMessage,
    PlaylistItemTitleMessage, PlaylistSelectMessage,
};

/// One decoded C2S playlist command: the `ws::schema` struct for the wire
/// message. The transport decodes the flat envelope through this enum, so a
/// shape violation nacks `invalid_payload` exactly where the old field reads
/// did.
#[derive(Clone, Debug)]
pub enum PlaylistCommand {
    Select(PlaylistSelectMessage),
    Advance(PlaylistAdvanceMessage),
    ItemError(PlaylistItemErrorMessage),
    ItemDuration(PlaylistItemDurationMessage),
    ItemTitle(PlaylistItemTitleMessage),
}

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

/// Decode one playlist command from the flat envelope value (the message
/// type plus its fields, as the handlers see them). Serde validates the
/// shape; range checks stay on the typed structs at the call site. `Err` is
/// the wire-shaped decode failure the caller maps to `invalid_payload`.
pub fn decode_playlist_command(
    msg_type: &str,
    envelope: &serde_json::Value,
) -> Result<PlaylistCommand, serde_json::Error> {
    match msg_type {
        "playlist:select" => serde_json::from_value(envelope.clone()).map(PlaylistCommand::Select),
        "playlist:advance" => {
            serde_json::from_value(envelope.clone()).map(PlaylistCommand::Advance)
        }
        "playlist:item:error" => {
            serde_json::from_value(envelope.clone()).map(PlaylistCommand::ItemError)
        }
        "playlist:item:duration" => {
            serde_json::from_value(envelope.clone()).map(PlaylistCommand::ItemDuration)
        }
        "playlist:item:title" => {
            serde_json::from_value(envelope.clone()).map(PlaylistCommand::ItemTitle)
        }
        _ => Err(serde::de::Error::custom(format!(
            "unknown playlist message type: {msg_type}"
        ))),
    }
}
