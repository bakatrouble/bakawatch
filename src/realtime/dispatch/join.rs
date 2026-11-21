//! `room:join` payload, caller, and S2C events (`PLAN.md` §2.3, T09).
//!
//! Validates the envelope payload with serde, resolves the caller (anonymous
//! `userId` + `userSecret` via [`crate::realtime::identity`], or an account
//! [`Caller`] whose session source is wired later), and builds the
//! `room:join:rejected`, `session:capabilities`, and `room:control` events.
//! The store-backed flow itself lives in [`super::flow`].
//!
//! `controlToken` is dropped: it is not a field here, so serde ignores it on
//! the wire (forward-compatible unknown-field rule, same as the transport).

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::super::admission::{Caller, RejectReason};
use super::super::state::{Role, RoomState};
use crate::ws::schema::s2c::{RoomControlMessage, RoomControlPayload, RoomStructurePayload};
use crate::ws::schema::s2c_notices::{
    RoomJoinRejectedMessage, RoomJoinRejectedPayload, SessionCapabilitiesMessage,
    SessionCapabilitiesPayload,
};

/// Session kind from `room:join` (§2.3). Defaults to `room`.
/// @openapi
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionKind {
    #[default]
    Room,
    Player,
    Control,
    Embed,
}

/// Validated `room:join` payload (§2.3). All wire names are camelCase.
/// Unknown fields (including the dropped `controlToken`) are ignored.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JoinPayload {
    /// Target room. Absent/blank means "create with a random slug".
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
    pub avatar_style: Option<String>,
    #[serde(default)]
    pub session_kind: SessionKind,
    #[serde(default)]
    pub initial_media_url: Option<String>,
}

/// Max `room:join` display-name length in characters.
pub const JOIN_USERNAME_MAX_CHARS: usize = 64;
/// Max `room:join` avatar-style key length in characters.
pub const JOIN_AVATAR_STYLE_MAX_CHARS: usize = 32;

/// Reject overlong display fields in a raw `room:join` message before the
/// join flow runs (the transport answers `invalid_payload`). Non-string or
/// absent fields are left to serde: this is a length bound only.
#[must_use]
pub fn join_display_fields_valid(username: Option<&str>, avatar_style: Option<&str>) -> bool {
    username
        .map(|name| name.chars().count() <= JOIN_USERNAME_MAX_CHARS)
        .unwrap_or(true)
        && avatar_style
            .map(|style| style.chars().count() <= JOIN_AVATAR_STYLE_MAX_CHARS)
            .unwrap_or(true)
}

/// Parse a `room:join` payload value into [`JoinPayload`].
pub fn parse_join_payload(payload: &Value) -> Result<JoinPayload, String> {
    serde_json::from_value(payload.clone()).map_err(|e| e.to_string())
}

/// `room:join:rejected` reasons (§2.3 plus the §2.8 addition).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JoinReject {
    PasswordRequired,
    InvalidPassword,
    CreateForbidden,
    SlugTaken,
    SlugInvalid,
    CustomSlugRequiresLogin,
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
            Self::CreateForbidden => "create_forbidden",
            Self::SlugTaken => "slug_taken",
            Self::SlugInvalid => "slug_invalid",
            Self::CustomSlugRequiresLogin => "custom_slug_requires_login",
            Self::RateLimited => "rate_limited",
            Self::IdentityMismatch => "identity_mismatch",
        }
    }
}

impl From<RejectReason> for JoinReject {
    fn from(reason: RejectReason) -> Self {
        match reason {
            RejectReason::CreateForbidden => Self::CreateForbidden,
            RejectReason::SlugInvalid => Self::SlugInvalid,
            RejectReason::SlugTaken => Self::SlugTaken,
            RejectReason::CustomSlugRequiresLogin => Self::CustomSlugRequiresLogin,
            RejectReason::Unknown => Self::SlugInvalid,
        }
    }
}

/// Resolve who is joining: an already-authenticated account [`Caller`] when
/// the session source supplies one (A01 wires this later), otherwise the
/// anonymous `userId` + `userSecret` pair. Anything else is
/// `identity_mismatch` — never a silent anonymous join.
pub fn resolve_caller(
    payload: &JoinPayload,
    account: Option<Caller>,
) -> Result<Caller, JoinReject> {
    if let Some(caller) = account {
        return Ok(caller);
    }
    match (&payload.user_id, &payload.user_secret) {
        (Some(id), Some(secret)) if !id.trim().is_empty() && !secret.is_empty() => {
            Ok(Caller::Anonymous {
                user_id: id.clone(),
                user_secret: secret.clone(),
            })
        }
        _ => Err(JoinReject::IdentityMismatch),
    }
}

/// Gate on the room password (§2.4): rooms without one admit everyone.
pub(crate) fn check_password(state: &RoomState, given: Option<&str>) -> Result<(), JoinReject> {
    if !state.room_security.join_password_enabled {
        return Ok(());
    }
    let Some(password) = given.filter(|p| !p.is_empty()) else {
        return Err(JoinReject::PasswordRequired);
    };
    if super::super::room_security::verify_join_password(state, password) {
        Ok(())
    } else {
        Err(JoinReject::InvalidPassword)
    }
}

/// `room:join:rejected` S2C envelope.
#[must_use]
pub fn rejected_event(reason: JoinReject, room_id: Option<&str>) -> Value {
    let message = RoomJoinRejectedMessage {
        msg_type: "room:join:rejected".to_owned(),
        payload: RoomJoinRejectedPayload {
            reason: reason.reason().to_owned(),
            room_id: room_id.map(str::to_owned),
        },
    };
    serde_json::to_value(message).unwrap_or(Value::Null)
}

/// `session:capabilities` S2C envelope for the joined user.
#[must_use]
pub fn capabilities_event(room_id: &str, user_id: &str, role: Role) -> Value {
    let message = SessionCapabilitiesMessage {
        msg_type: "session:capabilities".to_owned(),
        room_id: room_id.to_owned(),
        payload: SessionCapabilitiesPayload {
            room_id: room_id.to_owned(),
            user_id: user_id.to_owned(),
            role,
            can_mutate: !matches!(role, Role::Guest),
            viewer_token: None,
        },
    };
    serde_json::to_value(message).unwrap_or(Value::Null)
}

/// `room:control` S2C envelope: emitted whenever the structure changes
/// (join included). Instant, per §2.3.
#[must_use]
pub fn control_event(state: &RoomState) -> Value {
    let message = RoomControlMessage {
        msg_type: "room:control".to_owned(),
        room_id: state.room_id.clone(),
        payload: RoomControlPayload::Structure(RoomStructurePayload {
            room_id: state.room_id.clone(),
            current_index: state.current_index,
            playback: state.playback.clone(),
            structural_revision: state.structural_revision,
        }),
    };
    serde_json::to_value(message).unwrap_or(Value::Null)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn payload_parses_with_defaults_and_drops_control_token() {
        let payload = parse_join_payload(&json!({
            "roomId": "room-1",
            "userId": "u1",
            "userSecret": "s1",
            "controlToken": "dropped",
            "bogus": 1,
        }))
        .expect("parse");
        assert_eq!(payload.room_id.as_deref(), Some("room-1"));
        assert_eq!(payload.session_kind, SessionKind::Room);
    }

    #[test]
    fn payload_rejects_missing_room_id_type_mismatch() {
        assert!(parse_join_payload(&json!({"roomId": 42})).is_err());
    }

    #[test]
    fn typed_join_decoding_rejects_bad_envelopes() {
        use crate::ws::schema::c2s_room::RoomJoinMessage;
        // A full valid envelope decodes through the struct.
        let valid: RoomJoinMessage = serde_json::from_value(json!({
            "type": "room:join",
            "roomId": "room-1",
            "userId": "u1",
            "userSecret": "s1",
            "sessionKind": "player",
        }))
        .expect("valid join decodes");
        assert_eq!(valid.envelope.room_id.as_deref(), Some("room-1"));
        assert_eq!(valid.session_kind, SessionKind::Player);
        // Each invalid shape fails the struct decode; the transport maps
        // the failure to `room:error` / `invalid_payload` (the message
        // parses once into the typed union).
        for bad in [
            json!({"type": "room:join", "userId": 42}),
            json!({"type": "room:join", "sessionKind": "bogus"}),
            json!({"type": "room:join", "username": 42}),
        ] {
            assert!(
                serde_json::from_value::<RoomJoinMessage>(bad.clone()).is_err(),
                "reject {bad}"
            );
        }
        // A wrongly typed room id reads as absent (the room lookup ignores
        // it); the flow then rejects the join (a wrongly typed room id
        // reads as absent).
        let lenient: RoomJoinMessage = serde_json::from_value(json!({
            "type": "room:join",
            "roomId": 42,
            "userId": "u1",
            "userSecret": "s1",
        }))
        .expect("wrongly typed room id reads as absent");
        assert_eq!(lenient.envelope.room_id, None);
    }

    #[test]
    fn caller_needs_pair_or_session() {
        let bare = JoinPayload::default();
        assert_eq!(
            resolve_caller(&bare, None).unwrap_err(),
            JoinReject::IdentityMismatch
        );
        let account = Caller::Account {
            user_id: "u1".to_owned(),
            site_role: crate::realtime::admission::SiteRole::User,
        };
        assert!(resolve_caller(&bare, Some(account)).is_ok());
    }

    #[test]
    fn display_field_bounds_reject_overlong_values() {
        // A 65-char username is rejected; 64 passes.
        assert!(!join_display_fields_valid(
            Some(&"u".repeat(JOIN_USERNAME_MAX_CHARS + 1)),
            None
        ));
        assert!(join_display_fields_valid(
            Some(&"u".repeat(JOIN_USERNAME_MAX_CHARS)),
            None
        ));
        // A 33-char avatar style is rejected; 32 passes.
        assert!(!join_display_fields_valid(
            None,
            Some(&"s".repeat(JOIN_AVATAR_STYLE_MAX_CHARS + 1))
        ));
        assert!(join_display_fields_valid(
            None,
            Some(&"s".repeat(JOIN_AVATAR_STYLE_MAX_CHARS))
        ));
        // Absent fields are not length violations.
        assert!(join_display_fields_valid(None, None));
    }

    #[test]
    fn reject_wire_codes_cover_section_2_3() {
        for (reject, code) in [
            (JoinReject::PasswordRequired, "password_required"),
            (JoinReject::InvalidPassword, "invalid_password"),
            (JoinReject::CreateForbidden, "create_forbidden"),
            (JoinReject::SlugTaken, "slug_taken"),
            (JoinReject::SlugInvalid, "slug_invalid"),
            (
                JoinReject::CustomSlugRequiresLogin,
                "custom_slug_requires_login",
            ),
            (JoinReject::RateLimited, "rate_limited"),
            (JoinReject::IdentityMismatch, "identity_mismatch"),
        ] {
            assert_eq!(reject.reason(), code);
            assert_eq!(rejected_event(reject, None)["payload"]["reason"], code);
            assert_eq!(
                rejected_event(reject, Some("r1"))["payload"]["roomId"],
                "r1"
            );
        }
    }
}
