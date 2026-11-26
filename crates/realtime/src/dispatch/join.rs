//! `room:join` payload, caller, and S2C events.
//!
//! Validates the envelope payload with serde, resolves the caller (anonymous
//! `userId` + `userSecret` via [`crate::identity`], or an account
//! [`Caller`] whose session source is wired later), and builds the
//! `room:join:rejected`, `session:capabilities`, and `room:control` events.
//! A join never creates a room: creation is `POST /api/rooms`.
//! The store-backed flow itself lives in [`super::store_join`].
//!
//! `controlToken` is dropped: it is not a field here, so serde ignores it on
//! the wire (forward-compatible unknown-field rule, same as the transport).

use serde::Deserialize;
use serde_json::Value;

use crate::identity::argon::verify_join_password_async;
use crate::room::lifecycle::admission::anonymous_caller;
use crate::room::security::RoomSecurityError;
use bakawatch_schema::room::caller::Caller;
use bakawatch_schema::room::{Role, RoomState};
use bakawatch_schema::shared::RoomControlMessage;
use bakawatch_schema::shared::{RoomJoinRejectedMessage, SessionCapabilitiesMessage};

pub use bakawatch_schema::shared::SessionKind;

/// Validated `room:join` payload. All wire names are camelCase.
/// Unknown fields (including the dropped `controlToken`) are ignored.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JoinPayload {
    /// Target room. Required: a join never creates a room, so absent or blank
    /// is refused with `room_not_found`.
    #[serde(default)]
    pub room_id: Option<String>,
    #[serde(default)]
    pub user_id: Option<String>,
    #[serde(default)]
    pub user_secret: Option<String>,
    #[serde(default)]
    pub join_password: Option<String>,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub session_kind: SessionKind,
}

/// Max `room:join` display-name length in characters.
pub const JOIN_USERNAME_MAX_CHARS: usize = 64;
/// Reject overlong display fields in a raw `room:join` message before the
/// join flow runs (the transport answers `invalid_payload`). Non-string or
/// absent fields are left to serde: this is a length bound only.
#[must_use]
pub fn join_display_fields_valid(username: Option<&str>) -> bool {
    username.is_none_or(|name| name.chars().count() <= JOIN_USERNAME_MAX_CHARS)
}

/// Parse a `room:join` payload value into [`JoinPayload`].
pub fn parse_join_payload(payload: &Value) -> Result<JoinPayload, String> {
    serde_json::from_value(payload.clone()).map_err(|e| e.to_string())
}

/// `room:join:rejected` reasons.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JoinReject {
    PasswordRequired,
    InvalidPassword,
    /// The named room is not live (or no room was named).
    RoomNotFound,
    /// The payload does not decode into a join.
    InvalidPayload,
    RateLimited,
    IdentityMismatch,
}

impl JoinReject {
    /// Wire code for `room:join:rejected`.
    #[must_use]
    pub fn reason(self) -> &'static str {
        match self {
            Self::PasswordRequired => "password_required",
            Self::InvalidPassword => "invalid_password",
            Self::RoomNotFound => "room_not_found",
            Self::InvalidPayload => "invalid_payload",
            Self::RateLimited => "rate_limited",
            Self::IdentityMismatch => "identity_mismatch",
        }
    }
}

/// Resolve who is joining: an already-authenticated account [`Caller`] when
/// the session source supplies one, otherwise the anonymous `userId` +
/// `userSecret` pair. Anything else is `identity_mismatch` — never a silent
/// anonymous join.
pub fn resolve_caller(
    payload: &JoinPayload,
    account: Option<Caller>,
) -> Result<Caller, JoinReject> {
    if let Some(caller) = account {
        return Ok(caller);
    }
    anonymous_caller(payload.user_id.as_deref(), payload.user_secret.as_deref())
        .ok_or(JoinReject::IdentityMismatch)
}

/// The join-password decision, taken off-thread before the commit.
///
/// `hash` is the stored PHC string the candidate was checked against (`None`
/// when no password is set). The commit accepts `verdict` only while the room
/// still stores that same hash; otherwise the candidate is checked again on
/// the client's retry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PasswordCheck {
    /// Stored join-password hash the verdict was reached against.
    pub hash: Option<String>,
    /// `Ok` admits the caller; `Err` carries the rejection reason.
    pub verdict: Result<(), JoinReject>,
}

/// Gate on the room password: rooms without one admit everyone. The argon2
/// verify runs on the blocking pool, never inside the commit closure.
///
/// # Errors
///
/// [`RoomSecurityError`] only when the blocking verify task fails (fail closed).
pub(crate) async fn check_password(
    state: &RoomState,
    given: Option<&str>,
) -> Result<PasswordCheck, RoomSecurityError> {
    let hash = state.room_security.join_password_hash.clone();
    let verdict = if !state.room_security.join_password_enabled {
        Ok(())
    } else if let Some(password) = given.filter(|p| !p.is_empty()) {
        if verify_join_password_async(state, password).await? {
            Ok(())
        } else {
            Err(JoinReject::InvalidPassword)
        }
    } else {
        Err(JoinReject::PasswordRequired)
    };
    Ok(PasswordCheck { hash, verdict })
}

// `room:join:rejected` S2C envelope.
//
/// @channel /api/ws
/// Receive a join rejection.
/// Wrong or missing password, a room that does not exist, or a refused join.
/// @tag room
/// @receive RoomJoinRejected: $RoomJoinRejectedMessage
/// @openapi message RoomJoinRejected
/// name: room:join:rejected
#[must_use]
pub fn rejected_event(reason: JoinReject, room_id: Option<&str>) -> Value {
    serde_json::to_value(RoomJoinRejectedMessage::new(reason.reason(), room_id))
        .unwrap_or(Value::Null)
}

/// `session:capabilities` S2C envelope for the joined user.
#[must_use]
pub fn capabilities_event(room_id: &str, user_id: &str, role: Role) -> Value {
    serde_json::to_value(SessionCapabilitiesMessage::new(
        room_id, user_id, role, None,
    ))
    .unwrap_or(Value::Null)
}

// `room:control` S2C envelope: emitted whenever the structure changes
// (join included). Instant.
//
/// @channel /api/ws
/// Receive a room structure-change notice.
/// Emitted whenever the structural revision moves.
/// @tag room
/// @receive RoomControl: $RoomControlMessage
/// @openapi message RoomControl
/// name: room:control
#[must_use]
pub fn control_event(state: &RoomState) -> Value {
    serde_json::to_value(RoomControlMessage::structure(state)).unwrap_or(Value::Null)
}
