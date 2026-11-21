//! Admin room listing DTOs (`GET /api/admin/rooms`).

use serde::Serialize;

use bakasync_ws::realtime::state::OwnerKind;

/// One row of `GET /api/admin/rooms`: the room record projected to the list shape.
/// @openapi
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AdminRoomRow {
    pub id: String,
    pub slug: String,
    #[serde(rename = "ownerId")]
    pub owner_id: String,
    /// Owner kind (`user` or `anonymous`). The enum lives in WS-owned
    /// `realtime::state` and carries no HTTP annotation, so the schema is
    /// written out here; it matches the lowercase wire values.
    /// @openapi { type: string, enum: [user, anonymous] }
    #[serde(rename = "ownerKind")]
    pub owner_kind: OwnerKind,
    #[serde(rename = "participantCount")]
    pub participant_count: usize,
    #[serde(rename = "createdAt")]
    pub created_at: i64,
}

/// `GET /api/admin/rooms` response body.
/// @openapi
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AdminRoomsResponse {
    /// Room rows for the page, sorted by slug.
    pub rooms: Vec<AdminRoomRow>,
    /// Rows across all pages.
    pub total: usize,
}
