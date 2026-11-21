//! Typed C2S playlist command union: decode the flat envelope into one of
//! the eleven `playlist:*` message structs in
//! [`super::c2s_playlist`](crate::ws::schema::c2s_playlist).

use super::c2s_playlist::{
    PlaylistAdvanceMessage, PlaylistItemDurationMessage, PlaylistItemErrorMessage,
    PlaylistItemTitleMessage, PlaylistRemoveMessage, PlaylistRenameMessage, PlaylistReorderMessage,
    PlaylistRetryMessage, PlaylistSelectMessage,
};
use super::c2s_playlist_ingest::{PlaylistAddLocalMessage, PlaylistAddUrlMessage};

/// One decoded C2S playlist command: the `ws::schema` struct for the wire
/// message. The transport decodes the flat envelope through this enum, so a
/// shape violation nacks `invalid_payload` exactly where the old field reads
/// did.
#[derive(Clone, Debug)]
pub enum PlaylistCommand {
    AddUrl(PlaylistAddUrlMessage),
    AddLocal(PlaylistAddLocalMessage),
    Select(PlaylistSelectMessage),
    Advance(PlaylistAdvanceMessage),
    Reorder(PlaylistReorderMessage),
    Rename(PlaylistRenameMessage),
    Remove(PlaylistRemoveMessage),
    Retry(PlaylistRetryMessage),
    ItemError(PlaylistItemErrorMessage),
    ItemDuration(PlaylistItemDurationMessage),
    ItemTitle(PlaylistItemTitleMessage),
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
        "playlist:add:url" => serde_json::from_value(envelope.clone()).map(PlaylistCommand::AddUrl),
        "playlist:add:local" => {
            serde_json::from_value(envelope.clone()).map(PlaylistCommand::AddLocal)
        }
        "playlist:select" => serde_json::from_value(envelope.clone()).map(PlaylistCommand::Select),
        "playlist:advance" => {
            serde_json::from_value(envelope.clone()).map(PlaylistCommand::Advance)
        }
        "playlist:reorder" => {
            serde_json::from_value(envelope.clone()).map(PlaylistCommand::Reorder)
        }
        "playlist:rename" => serde_json::from_value(envelope.clone()).map(PlaylistCommand::Rename),
        "playlist:remove" => serde_json::from_value(envelope.clone()).map(PlaylistCommand::Remove),
        "playlist:retry" => serde_json::from_value(envelope.clone()).map(PlaylistCommand::Retry),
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
