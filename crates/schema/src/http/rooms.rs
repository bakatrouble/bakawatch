//! Rooms schemas.

use crate::http::AnonymousIdentity;
use crate::room::{Role, SponsorBlockPatch};
use crate::shared::ImportOutcome;
use crate::shared::RoomStateView;
use serde::{Deserialize, Deserializer, Serialize};

// Room endpoint DTOs (`DELETE /api/rooms/{id}`, `PUT
// /api/rooms/{id}/participants/{userId}/role`).

/// `PUT /api/rooms/{id}/participants/{userId}/role` JSON body: the new
/// role for one participant (`moderator` or `guest`; `owner` is rejected
/// as `invalid_payload`). Anonymous owners pass their browser-kept identity;
/// logged-in callers only send the role.
/// @openapi
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParticipantRoleRequest {
    /// New role for the target participant.
    pub role: Role,
    /// Anonymous owner identity (ignored when a session is present).
    #[serde(default)]
    pub identity: AnonymousIdentity,
}

/// `POST /api/rooms/{id}/participants/{userId}/kick` JSON body. Moderators
/// and owners pass their browser-kept identity when there is no session;
/// the body may be empty `{}` for a logged-in caller.
/// @openapi
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParticipantKickRequest {
    /// Anonymous caller identity (ignored when a session is present).
    #[serde(default)]
    pub identity: AnonymousIdentity,
}

/// `DELETE /api/rooms/{id}` JSON body. Anonymous owners pass their
/// browser-kept identity; logged-in callers only need `confirm`.
/// @openapi
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteRequest {
    /// Must equal the room slug exactly.
    pub confirm: String,
    /// Anonymous owner identity (ignored when a session is present).
    #[serde(default)]
    pub identity: AnonymousIdentity,
}

// My-rooms endpoint DTOs (`GET /api/me/rooms`).
/// Maximum rows returned by `GET /api/me/rooms`.
pub const MY_ROOMS_MAX: usize = 200;

/// The current playlist item of one `GET /api/me/rooms` row:
/// the name (or the URL when the item has no name) plus the server
/// thumbnail when one was generated. Null when the room has nothing queued.
/// @openapi
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CurrentItem {
    /// Item name, or the source URL when the item has no name.
    pub name: String,
    /// Served thumbnail (`/api/thumbnails/{key}`), null when none.
    pub thumbnail_url: Option<String>,
}

/// One row of `GET /api/me/rooms`: the owned room projected to the list
/// shape the web modal depends on.
/// @openapi
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MyRoomRow {
    /// Room slug.
    #[serde(rename = "roomId")]
    pub room_id: String,
    /// Optional display name; null when unset.
    #[serde(
        rename = "displayName",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub display_name: Option<String>,
    /// `ownerUpdatedAt` in unix millis.
    #[serde(rename = "createdAt")]
    pub created_at: i64,
    /// Whether a join password is set.
    #[serde(rename = "hasPassword")]
    pub has_password: bool,
    /// Room permanence: custom-slug rooms are permanent and never
    /// swept; random-slug rooms are temporary and cleaned up after 24 h empty.
    /// Effective value (custom-slug rooms read as permanent via `is_permanent`).
    #[serde(rename = "permanent")]
    pub permanent: bool,
    /// Role newcomers join with (`guest` or `moderator`).
    #[serde(rename = "defaultJoinRole")]
    pub default_join_role: String,
    /// Current playlist item; null when nothing is queued.
    #[serde(rename = "currentItem")]
    pub current_item: Option<CurrentItem>,
    /// Joined viewers: the live participant count.
    #[serde(rename = "viewerCount")]
    pub viewer_count: usize,
}

/// `GET /api/me/rooms` response body.
/// @openapi
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MyRoomsResponse {
    /// Owned rooms, newest first, at most [`MY_ROOMS_MAX`].
    pub rooms: Vec<MyRoomRow>,
}

// Playlist REST DTOs (`POST/PATCH/DELETE /api/rooms/{id}/playlist/...`).
//
// Every mutating body nests the optional anonymous [`AnonymousIdentity`]
// pair as a typed `identity` field: logged-in callers use the session
// cookie and omit it, anonymous callers attach the browser-kept pair.
// Success bodies reuse the shared wire shapes: the updated playlist state
// nests [`RoomStateView`], the created item for adds, and the shared
// [`ImportOutcome`] for imports.
/// `POST /api/rooms/{id}/playlist/items` JSON body: queue a remote URL.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct AddUrlRequest {
    /// Remote media URL (SSRF-gated, room limit enforced).
    pub url: String,
    /// Display name; defaults to the URL when absent.
    #[serde(default)]
    pub name: Option<String>,
    /// Anonymous caller identity (ignored when a session is present).
    #[serde(default)]
    pub identity: AnonymousIdentity,
}

/// `POST /api/rooms/{id}/playlist/items/local` JSON body: queue a
/// provider-held local file announced with `local-media:ready`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct AddLocalRequest {
    /// Provider's local media id (uuid).
    pub local_media_id: String,
    /// Sanitized display title.
    pub name: String,
    /// Provider-declared MIME type.
    pub mime_type: String,
    /// File size in bytes, `1..=MAX_SIZE_BYTES`.
    pub size_bytes: u64,
    /// Early duration probe in seconds, when known.
    #[serde(default)]
    pub duration_seconds: Option<f64>,
    /// Anonymous caller identity (ignored when a session is present).
    #[serde(default)]
    pub identity: AnonymousIdentity,
}

/// `PATCH /api/rooms/{id}/playlist/items/{itemId}` JSON body: rename an item.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct RenameRequest {
    /// New display name (blank names rejected).
    pub name: String,
    /// Anonymous caller identity (ignored when a session is present).
    #[serde(default)]
    pub identity: AnonymousIdentity,
}

/// `POST /api/rooms/{id}/playlist/items/{itemId}/move` JSON body: move an
/// item within the playlist. The item's own id is the move source; only the
/// destination index travels in the body.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct MoveRequest {
    /// 0-based position to move the item to.
    pub to_index: u64,
    /// Anonymous caller identity (ignored when a session is present).
    #[serde(default)]
    pub identity: AnonymousIdentity,
}

/// `POST /api/rooms/{id}/playlist/import` JSON body: import preview entries
/// into the playlist.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct ImportRequest {
    /// Preview id from an earlier `playlist:preview` round-trip.
    pub preview_id: String,
    /// Entry ids to import, in request order.
    pub entry_ids: Vec<String>,
    /// Anonymous caller identity (ignored when a session is present).
    #[serde(default)]
    pub identity: AnonymousIdentity,
}

/// Bodies that only carry the anonymous pair: `DELETE .../items/{itemId}`
/// and `POST .../items/{itemId}/retry` have no other fields.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct PlaylistAuthBody {
    /// Anonymous caller identity (ignored when a session is present).
    #[serde(default)]
    pub identity: AnonymousIdentity,
}

/// Success body for playlist mutations: the room id plus the shared
/// [`RoomStateView`] (playlist, position, structural revision).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct PlaylistStateResponse {
    /// Room slug.
    pub room_id: String,
    /// Shared playlist + position + structural revision slice.
    pub state: RoomStateView,
}

/// Success body for `POST .../playlist/import`: the per-entry
/// [`ImportOutcome`].
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct ImportResponse {
    /// Shared per-entry outcome.
    pub outcome: ImportOutcome,
}

// `PATCH /api/rooms/{id}/settings` DTO: every field optional, with
// present-null distinguished from absent on the tri-state fields.
/// Absent reads as `None` (leave unchanged); present-null reads as
/// `Some(None)` (clear); any other value decodes as `Some(Some(_))`. A
/// wrongly typed present value is a decode error, so the handler answers
/// `invalid_payload`, matching the other field reads. This is the
/// standard serde `Option<Option<T>>` pattern behind
/// `#[serde(default, deserialize_with = "opt_opt")]`.
#[allow(
    clippy::option_option,
    reason = "serde three-state field (absent/null/value); the standard Option<Option<T>> pattern."
)]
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
    /// SponsorBlock settings (owner only): on/off and per-category modes.
    #[serde(default)]
    pub sponsor_block: Option<SponsorBlockPatch>,
    /// Anonymous owner identity (ignored when a session is present).
    #[serde(default)]
    pub identity: AnonymousIdentity,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::room::SponsorMode;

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
    fn sponsor_block_patch_takes_the_switch_and_named_categories() {
        let parsed = patch(serde_json::json!({
            "sponsorBlock": { "enabled": false, "categories": { "sponsor": "show", "intro": "skip" } },
        }));
        let block = parsed.sponsor_block.expect("sponsorBlock present");
        assert_eq!(block.enabled, Some(false));
        assert_eq!(block.categories.get("sponsor"), Some(&SponsorMode::Show));
        assert_eq!(block.categories.get("intro"), Some(&SponsorMode::Skip));
        let parsed = patch(serde_json::json!({ "sponsorBlock": {} }));
        assert_eq!(parsed.sponsor_block, Some(SponsorBlockPatch::default()));
        assert_eq!(patch(serde_json::json!({})).sponsor_block, None);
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
            serde_json::json!({ "sponsorBlock": { "categories": { "sponsor": "maybe" } } }),
            serde_json::json!({ "sponsorBlock": { "enabled": "yes" } }),
        ] {
            assert!(
                serde_json::from_value::<RoomSettingsPatch>(body.clone()).is_err(),
                "rejects {body}"
            );
        }
    }
}
