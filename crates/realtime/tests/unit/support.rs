//! Fixtures shared by the realtime integration tests. Built on the crate's
//! public APIs only; nothing here ships in the library.

use bakawatch_realtime::identity::IdentityError;
use bakawatch_realtime::identity::argon::{hash_join_password, verify_secret_async};
use bakawatch_schema::room::RoomState;
use bakawatch_schema::room::rules::security::{RoomSecurityError, apply_join_password};
use bakawatch_schema::shared::{PlaybackCommand, PlaybackError, PlaylistCommand};
use bakawatch_schema::ws::ClientMessage;
use bakawatch_schema::ws::client::NotPlaylistCommand;
use bakawatch_store::Store;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rand::Rng as _;
use serde_json::Value;

/// A fresh anonymous user secret: 32 random bytes, base64url without padding
/// (43 ASCII characters).
pub fn generate_secret() -> String {
    let mut bytes = [0u8; 32];
    rand::rng().fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

/// Check `secret` against the identity hash stored for `user_id` in
/// `room:{room_id}:identity`. `Ok(false)` for an unknown user; the hash
/// check itself runs through the production argon wrapper.
pub async fn verify_identity(
    store: &Store,
    room_id: &str,
    user_id: &str,
    secret: &str,
) -> Result<bool, IdentityError> {
    let stored: Option<String> = store.live.identity_hash(room_id, user_id).await?;
    match stored {
        Some(hash) => verify_secret_async(secret, &hash).await,
        None => Ok(false),
    }
}

/// Synchronous join-password setter for fixtures: the same validation and
/// stored fields as the production `set_join_password_async`, hashing on the
/// calling thread.
pub fn set_join_password(
    state: &mut RoomState,
    password: &str,
    now_ms: i64,
) -> Result<(), RoomSecurityError> {
    if password.is_empty() {
        return Err(RoomSecurityError::EmptyPassword);
    }
    let (hash, salt) = hash_join_password(password)?;
    apply_join_password(state, hash, salt, now_ms);
    Ok(())
}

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
    PlaybackCommand::try_from(&msg)
}

/// Decode one playlist command; `Err` is the wire-shaped decode failure.
pub fn decode_playlist(
    msg_type: &str,
    envelope: &Value,
) -> Result<PlaylistCommand, NotPlaylistCommand> {
    let msg = client_message(msg_type, envelope).map_err(|_| NotPlaylistCommand)?;
    PlaylistCommand::try_from(&msg)
}
