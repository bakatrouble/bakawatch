//! `GET /api/admin/rooms`: admin-only room listing sorted by slug.
//! `total` counts every readable room; index ids
//! without a state are skipped with a warning. `createdAt` is
//! `ownerUpdatedAt` in unix millis.
use axum::{
    Json, Router,
    extract::{Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
};

use super::admin::{AdminState, internal_error, require_admin};
use bakawatch_schema::http::AdminRoomRow;
use bakawatch_schema::http::AdminRoomsResponse;
use bakawatch_schema::http::ListQuery;
use bakawatch_schema::http::admin::ADMIN_LIST_MAX_LIMIT;

/// List rooms (admin only).
/// Paginated admin-only room list sorted by slug.
/// @route GET /api/admin/rooms
/// @tag Admin
/// @scope http
/// @security sessionCookie
/// @query-param limit: u64 default=50 "Page size, clamped to 200"
/// @query-param offset: u64 default=0 "Rows to skip"
/// @return 200: $AdminRoomsResponse "Room rows with total"
/// @return 401: $ProblemBody application/problem+json "No session"
/// @return 403: $ProblemBody application/problem+json "Admin role required"
/// @return 500: $ProblemBody application/problem+json "Authentication backend unavailable"
pub async fn list_rooms(
    State(state): State<AdminState>,
    session: tower_sessions::Session,
    Query(query): Query<ListQuery>,
) -> Response {
    if let Err(response) = require_admin(&state.store, &session).await {
        return *response;
    }
    let limit = query.limit.min(ADMIN_LIST_MAX_LIMIT);
    let Some(page) =
        bakawatch_realtime::listing::admin_rooms::list_rooms(&state.store, limit, query.offset)
            .await
    else {
        return internal_error();
    };
    let rooms: Vec<AdminRoomRow> = page
        .rooms
        .into_iter()
        .map(|room| AdminRoomRow {
            slug: room.room_id.clone(),
            id: room.room_id,
            owner_id: room.owner_id,
            owner_kind: room.owner_kind,
            participant_count: room.participant_count,
            created_at: room.created_at,
            updated_at: room.updated_at,
        })
        .collect();
    let body = AdminRoomsResponse {
        rooms,
        total: page.total,
    };
    (StatusCode::OK, Json(body)).into_response()
}

/// Route for `GET /api/admin/rooms`, mounted under the session layer.
pub fn router(state: AdminState) -> Router {
    Router::new()
        .route("/admin/rooms", get(list_rooms))
        .with_state(state)
}
