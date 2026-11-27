//! Flat-envelope decoders for the realtime tests. The envelope is tagged with
//! its message type and decoded through the typed `ClientMessage` union, the
//! same path the transport takes; the converters then build the command.

use bakawatch_schema::shared::{PlaybackCommand, PlaybackError, PlaylistCommand};
use bakawatch_schema::ws::ClientMessage;
use bakawatch_schema::ws::client::{playback_command_from_message, playlist_command_from_message};
use serde_json::Value;

/// Tag the flat envelope with `msg_type` (the routing key) and parse it into
/// the typed union. A non-object envelope has no tag and fails to parse.
fn client_message(msg_type: &str, envelope: &Value) -> Result<ClientMessage, serde_json::Error> {
    let mut tagged = envelope.clone();
    if let Some(object) = tagged.as_object_mut() {
        object.insert("type".to_owned(), Value::String(msg_type.to_owned()));
    }
    serde_json::from_value(tagged)
}

/// Decode one playback command; `Err` is the `invalid_payload` nack.
pub fn decode_playback(msg_type: &str, envelope: &Value) -> Result<PlaybackCommand, PlaybackError> {
    let msg = client_message(msg_type, envelope).map_err(|_| PlaybackError::InvalidPayload)?;
    playback_command_from_message(&msg)
}

/// Decode one playlist command; `Err` is the wire-shaped decode failure.
pub fn decode_playlist(
    msg_type: &str,
    envelope: &Value,
) -> Result<PlaylistCommand, serde_json::Error> {
    playlist_command_from_message(&client_message(msg_type, envelope)?)
}
