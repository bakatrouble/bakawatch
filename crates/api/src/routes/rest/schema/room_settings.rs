//! `PATCH /api/rooms/{id}/settings` DTO: every field optional, with
//! present-null distinguished from absent on the tri-state fields.

use serde::{Deserialize, Deserializer};

use super::shared::AnonymousIdentity;
use bakasync_ws::realtime::state::Role;

/// Absent reads as `None` (leave unchanged); present-null reads as
/// `Some(None)` (clear); any other value decodes as `Some(Some(_))`. A
/// wrongly typed present value is a decode error, so the handler answers
/// `invalid_payload` exactly like the old WS field reads did. This is the
/// standard serde `Option<Option<T>>` pattern behind
/// `#[serde(default, deserialize_with = "opt_opt")]`.
#[allow(clippy::option_option)] // serde three-state field (absent/null/value); the standard Option<Option<T>> pattern.
fn opt_opt<'de, T, D>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

/// `PATCH /api/rooms/{id}/settings` JSON body. Absent field = unchanged.
/// `joinPassword`, `youtubeIframe`, and `displayName` are tri-state: null
/// clears, a value sets. Anonymous owners pass their browser-kept identity;
/// logged-in callers only send the fields they change.
/// @openapi
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomSettingsPatch {
    /// Join password: string sets it (empty is rejected), null clears it.
    #[serde(default, deserialize_with = "opt_opt")]
    pub join_password: Option<Option<String>>,
    /// Default role for newly joined users (`moderator` or `guest`).
    /// Explicit null is rejected (`invalid_payload`): unlike the tri-state
    /// fields, there is no "clear" for the default role.
    #[serde(default, deserialize_with = "opt_opt")]
    pub default_role: Option<Option<Role>>,
    /// YouTube IFrame override: boolean pins the room, null clears back to
    /// the server default.
    #[serde(default, deserialize_with = "opt_opt")]
    pub youtube_iframe: Option<Option<bool>>,
    /// Display name: string sets it (blank clears to the slug), null
    /// clears to the slug.
    #[serde(default, deserialize_with = "opt_opt")]
    pub display_name: Option<Option<String>>,
    /// New custom slug for the room (signed-in owner only).
    #[serde(default)]
    pub slug: Option<String>,
    /// Anonymous owner identity (ignored when a session is present).
    #[serde(default)]
    pub identity: AnonymousIdentity,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn patch(json: serde_json::Value) -> RoomSettingsPatch {
        serde_json::from_value(json).expect("patch parses")
    }

    #[test]
    fn empty_body_changes_nothing() {
        let parsed = patch(serde_json::json!({}));
        assert_eq!(parsed.join_password, None);
        assert_eq!(parsed.default_role, None);
        assert_eq!(parsed.youtube_iframe, None);
        assert_eq!(parsed.display_name, None);
        assert_eq!(parsed.slug, None);
    }

    #[test]
    fn tristate_distinguishes_absent_null_and_value() {
        let parsed = patch(serde_json::json!({
            "joinPassword": null,
            "youtubeIframe": true,
            "displayName": "Lounge",
        }));
        assert_eq!(parsed.join_password, Some(None));
        assert_eq!(parsed.youtube_iframe, Some(Some(true)));
        assert_eq!(parsed.display_name, Some(Some("Lounge".to_owned())));
        assert_eq!(parsed.default_role, None);
    }

    #[test]
    fn default_role_accepts_guest_and_moderator() {
        let parsed = patch(serde_json::json!({ "defaultRole": "moderator" }));
        assert_eq!(parsed.default_role, Some(Some(Role::Moderator)));
        let parsed = patch(serde_json::json!({ "defaultRole": "guest" }));
        assert_eq!(parsed.default_role, Some(Some(Role::Guest)));
    }

    #[test]
    fn wrongly_typed_values_reject_the_body() {
        for body in [
            serde_json::json!({ "joinPassword": 42 }),
            serde_json::json!({ "youtubeIframe": "yes" }),
            serde_json::json!({ "displayName": 42 }),
            serde_json::json!({ "defaultRole": "superadmin" }),
            serde_json::json!({ "defaultRole": 42 }),
            serde_json::json!({ "slug": 42 }),
        ] {
            assert!(
                serde_json::from_value::<RoomSettingsPatch>(body.clone()).is_err(),
                "rejects {body}"
            );
        }
    }
}
