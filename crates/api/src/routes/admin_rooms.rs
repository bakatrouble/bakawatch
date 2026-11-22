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
use serde_json::json;
use tower_sessions::SessionStore;

use super::admin::{AdminState, internal_error, require_admin};
use crate::schema::admin::{ADMIN_LIST_MAX_LIMIT, ListQuery};
use crate::schema::admin_rooms::AdminRoomRow;
use bakasync_domain::accounts::AccountRepo;
use bakasync_store::AuditLog;
use bakasync_store::admin::AdminBackend;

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
pub async fn list_rooms<A, T>(
    State(state): State<AdminState<A, T>>,
    session: tower_sessions::Session,
    Query(query): Query<ListQuery>,
) -> Response
where
    A: AdminBackend + AccountRepo + AuditLog + Clone + Send + Sync + 'static,
    T: SessionStore + Clone + Send + Sync + 'static,
{
    if let Err(response) = require_admin(&state.backend, &session).await {
        return *response;
    }
    let limit = query.limit.min(ADMIN_LIST_MAX_LIMIT);
    let Some(page) =
        bakasync_realtime::admin_rooms::list_rooms(&state.backend, limit, query.offset).await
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
        })
        .collect();
    (
        StatusCode::OK,
        Json(json!({ "rooms": rooms, "total": page.total })),
    )
        .into_response()
}

/// Route for `GET /api/admin/rooms`, mounted under the session layer.
pub fn router<A, T>(state: AdminState<A, T>) -> Router
where
    A: AdminBackend + AccountRepo + AuditLog + Clone + Send + Sync + 'static,
    T: SessionStore + Clone + Send + Sync + 'static,
{
    Router::new()
        .route("/admin/rooms", get(list_rooms::<A, T>))
        .with_state(state)
}
