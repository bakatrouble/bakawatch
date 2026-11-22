//! `GET /api/admin/rooms`: admin-only room listing sorted by slug
//! (`PLAN.md` §2.2, §2.10). `total` counts every readable room; index ids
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
use super::admin_store::AdminBackend;
use crate::routes::rest::schema::admin::{ADMIN_LIST_MAX_LIMIT, ListQuery};
use crate::routes::rest::schema::admin_rooms::AdminRoomRow;
use bakasync_store::{AccountRepo, AuditLog};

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
    let Ok(mut states) = state.backend.list_room_states().await else {
        return internal_error();
    };
    states.sort_by(|a, b| a.room_id.cmp(&b.room_id));
    let total = states.len();
    #[allow(clippy::cast_possible_truncation)]
    // clamped to ADMIN_LIST_MAX_LIMIT (200) above; fits usize.
    let limit = query.limit.min(ADMIN_LIST_MAX_LIMIT) as usize;
    let offset = usize::try_from(query.offset).map_or(total, |offset| offset.min(total));
    let end = offset.saturating_add(limit).min(total);
    let rooms: Vec<AdminRoomRow> = states[offset..end]
        .iter()
        .map(|saved| AdminRoomRow {
            id: saved.room_id.clone(),
            slug: saved.room_id.clone(),
            owner_id: saved.owner_id.clone(),
            owner_kind: saved.owner_kind,
            participant_count: saved.participants.len(),
            created_at: saved.owner_updated_at,
        })
        .collect();
    (
        StatusCode::OK,
        Json(json!({ "rooms": rooms, "total": total })),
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
        .route("/api/admin/rooms", get(list_rooms::<A, T>))
        .with_state(state)
}
