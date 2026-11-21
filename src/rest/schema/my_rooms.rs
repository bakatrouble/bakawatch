//! My-rooms endpoint DTOs (`GET /api/me/rooms`).

use serde::Serialize;

/// Maximum rows returned by `GET /api/me/rooms`.
pub const MY_ROOMS_MAX: usize = 200;

/// The current playlist item of one `GET /api/me/rooms` row (SYNC-167):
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
    /// Room slug (public `roomId`, SYNC-186).
    #[serde(rename = "roomId")]
    pub room_id: String,
    /// Immutable internal id alongside the public slug (SYNC-186).
    pub id: String,
    /// Optional display name (SYNC-150); null when unset.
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
    /// Room permanence (SYNC-160): custom-slug rooms are permanent and never
    /// swept; random-slug rooms are temporary and cleaned up after 24 h empty.
    /// Effective value (custom-slug rooms read as permanent via `is_permanent`).
    #[serde(rename = "permanent")]
    pub permanent: bool,
    /// Role newcomers join with (`guest` or `moderator`).
    #[serde(rename = "defaultJoinRole")]
    pub default_join_role: String,
    /// Current playlist item (SYNC-167); null when nothing is queued.
    #[serde(rename = "currentItem")]
    pub current_item: Option<CurrentItem>,
    /// Joined viewers (SYNC-167): the live participant count.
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
