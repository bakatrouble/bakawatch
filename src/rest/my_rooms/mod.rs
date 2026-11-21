//! `GET /api/me/rooms`: rooms owned by the logged-in account (`PLAN.md`
//! §2.2). Owned means the room state's `owner_id` equals the session
//! account id with `ownerKind == user`; anonymous-owned rooms are never
//! listed. Rows are sorted by `createdAt` descending, capped at 200.
//! Anonymous callers (no session, unknown uid, disabled account) get `401`
//! with the same `unauthenticated` shape as the admin routes.

#[cfg(test)]
mod fake;
#[cfg(test)]
#[allow(dead_code)]
#[allow(clippy::duplicate_mod)]
#[path = "../../../tests/support/kevy_store.rs"]
mod kevy_store;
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
use crate::auth::caller;
use crate::realtime::playlist_thumbnail::item_thumbnail_url;
use crate::realtime::state::{OwnerKind, RoomState, public_slug};
use crate::rest::schema::my_rooms::{CurrentItem, MY_ROOMS_MAX, MyRoomRow};
use crate::storage::valkey::Store;
use crate::storage::{AccountRepo, LiveRoomState, RoomRegistry};

/// Build the card's current-item projection from live room state: the item
/// at `current_index`, with the name falling back to the source URL and
/// the server thumbnail when one was stamped (SYNC-147).
fn current_item_of(state: &RoomState) -> Option<CurrentItem> {
    let item = state.playlist.get(state.current_index)?;
    let name = if item.name.trim().is_empty() {
        item.source_url.clone()
    } else {
        item.name.clone()
    };
    Some(CurrentItem {
        name,
        thumbnail_url: item_thumbnail_url(item).map(str::to_owned),
    })
}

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
    let states = match state.backend.list_owned_rooms(&account.uid).await {
        Ok(states) => states,
        Err(_) => return internal_error(),
    };
    // `list_owned_rooms` already returns only this account's
    // user-owned rooms; the filter re-asserts the contract below. The card
    // fields (SYNC-167) read the live record — the registry row goes stale
    // after creation — falling back to it when the live state is gone.
    let mut rows: Vec<MyRoomRow> = Vec::with_capacity(states.len());
    for saved in states
        .into_iter()
        .filter(|saved| saved.owner_kind == OwnerKind::User && saved.owner_id == account.uid)
    {
        let slug = public_slug(&saved).to_owned();
        let live = match state.backend.live_room_state(&slug).await {
            Ok(Some(live)) => live,
            _ => saved.clone(),
        };
        rows.push(MyRoomRow {
            room_id: slug,
            id: saved.id.clone(),
            display_name: saved.display_name.clone(),
            created_at: saved.owner_updated_at,
            has_password: saved.room_security.join_password_hash.is_some(),
            permanent: crate::realtime::state::is_permanent(&saved),
            default_join_role: serde_json::to_value(saved.room_security.default_join_role)
                .expect("Role serializes to a string")
                .as_str()
                .unwrap_or("guest")
                .to_owned(),
            current_item: current_item_of(&live),
            viewer_count: live.participants.len(),
        });
    }
    rows.sort_by(|a, b| {
        b.created_at
            .cmp(&a.created_at)
            .then_with(|| a.room_id.cmp(&b.room_id))
    });
    rows.truncate(MY_ROOMS_MAX);
    (StatusCode::OK, Json(json!({ "rooms": rows }))).into_response()
}

/// Route for `GET /api/me/rooms`, mounted under the session layer.
pub fn router<S>(state: MyRoomsState<S>) -> Router
where
    S: AccountRepo + RoomRegistry + LiveRoomState + Clone + Send + Sync + 'static,
{
    Router::new()
        .route("/api/me/rooms", get(list_my_rooms::<S>))
        .with_state(state)
}

#[cfg(test)]
mod tests;
