//! `GET /api/me/rooms`: rooms owned by the logged-in account. Owned means
//! the account id holds the owner role in the room; anonymous owners are
//! never listed, and a room with several owners is listed for each of them. Rows are sorted by `createdAt` descending, capped at 200.
//! Anonymous callers (no session, unknown uid, disabled account) get `401`
//! with the same `unauthenticated` shape as the admin routes.

use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
};
use tower_sessions::Session;

use crate::routes::admin::{err, internal_error};
use bakawatch_auth::caller;
use bakawatch_realtime::listing::owned_rooms::{RoomCard, owned_room_cards};
use bakawatch_schema::http::rooms::MY_ROOMS_MAX;
use bakawatch_schema::http::{CurrentItem, MyRoomRow, MyRoomsResponse};
use bakawatch_store::Store;

/// Handler state: the connected store.
#[derive(Debug, Clone)]
pub struct MyRoomsState {
    /// The store: rooms (registry and live records) and accounts.
    pub store: Store,
}

impl MyRoomsState {
    /// Build handler state over the connected store.
    #[must_use]
    pub fn new(store: Store) -> Self {
        Self { store }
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
pub async fn list_my_rooms(State(state): State<MyRoomsState>, session: Session) -> Response {
    let account = match caller::session_account(&state.store, &session).await {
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
    let Some(cards) = owned_room_cards(&state.store, &account.uid, MY_ROOMS_MAX).await else {
        return internal_error();
    };
    let rooms: Vec<MyRoomRow> = cards.into_iter().map(row_of).collect();
    (StatusCode::OK, Json(MyRoomsResponse { rooms })).into_response()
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
pub fn router(state: MyRoomsState) -> Router {
    Router::new()
        .route("/me/rooms", get(list_my_rooms))
        .with_state(state)
}
