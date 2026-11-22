//! `GET /api/me/rooms`: rooms owned by the logged-in account. Owned means
//! the room state's `owner_id` equals the session
//! account id with `ownerKind == user`; anonymous-owned rooms are never
//! listed. Rows are sorted by `createdAt` descending, capped at 200.
//! Anonymous callers (no session, unknown uid, disabled account) get `401`
//! with the same `unauthenticated` shape as the admin routes.

use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
};
use serde_json::json;
use tower_sessions::Session;

use super::admin::{err, internal_error};
use crate::schema::my_rooms::{CurrentItem, MY_ROOMS_MAX, MyRoomRow};
use bakasync_auth::caller;
use bakasync_domain::accounts::AccountRepo;
use bakasync_realtime::owned_rooms::{RoomCard, owned_room_cards};
use bakasync_store::valkey::Store;
use bakasync_store::{LiveRoomState, RoomRegistry};

/// Shared handler state: the room backend (reads room states) plus the
/// account backend (maps the session to an account id).
#[derive(Debug, Clone)]
pub struct MyRoomsState<S = Store> {
    /// Room states and account rows (Valkey in prod, fake in tests).
    pub backend: S,
}

impl<S> MyRoomsState<S> {
    /// Build handler state from a backend.
    pub fn new(backend: S) -> Self {
        Self { backend }
    }
}

/// List the rooms you own, newest first.
/// `401` without a logged-in account, `500` on a backend failure, else
/// `200` with the owned rooms.
/// @route GET /api/me/rooms
/// @tag Rooms
/// @scope http
/// @security sessionCookie
/// @return 200: $MyRoomsResponse "Rooms owned by the logged-in account"
/// @return 401: $ProblemBody application/problem+json "No session"
/// @return 500: $ProblemBody application/problem+json "Authentication backend unavailable"
pub async fn list_my_rooms<S>(State(state): State<MyRoomsState<S>>, session: Session) -> Response
where
    S: AccountRepo + RoomRegistry + LiveRoomState + Clone + Send + Sync + 'static,
{
    let account = match caller::session_account(&state.backend, &session).await {
        Ok(Some(row)) => row,
        Ok(None) => {
            return err(
                StatusCode::UNAUTHORIZED,
                "unauthenticated",
                "authentication required",
            );
        }
        Err(_) => return internal_error(),
    };
    let Some(cards) = owned_room_cards(&state.backend, &account.uid, MY_ROOMS_MAX).await else {
        return internal_error();
    };
    let rows: Vec<MyRoomRow> = cards.into_iter().map(row_of).collect();
    (StatusCode::OK, Json(json!({ "rooms": rows }))).into_response()
}

/// The response row for one owned room card.
fn row_of(card: RoomCard) -> MyRoomRow {
    MyRoomRow {
        room_id: card.room_id,
        display_name: card.display_name,
        created_at: card.created_at,
        has_password: card.has_password,
        permanent: card.permanent,
        default_join_role: card.default_join_role,
        current_item: card.current_item.map(|item| CurrentItem {
            name: item.name,
            thumbnail_url: item.thumbnail_url,
        }),
        viewer_count: card.viewer_count,
    }
}

/// Route for `GET /api/me/rooms`, mounted under the session layer.
pub fn router<S>(state: MyRoomsState<S>) -> Router
where
    S: AccountRepo + RoomRegistry + LiveRoomState + Clone + Send + Sync + 'static,
{
    Router::new()
        .route("/me/rooms", get(list_my_rooms::<S>))
        .with_state(state)
}
