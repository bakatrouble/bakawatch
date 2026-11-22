//! Playlist mutations over REST (`POST/PATCH/DELETE
//! /api/rooms/{id}/playlist/...`).
//!
//! The seven user-driven mutations — add url, add
//! local, reorder (by item), rename, remove, retry, import — live here.
//! Each handler loads the room, authorizes through
//! [`authorize_playlist_mutation`](super::playlist_access::authorize_playlist_mutation)
//! (session account or anonymous pair, owner-or-moderator via the shared
//! gate), runs the same pure reducer the WS path ran
//! ([`playlist_cmd`](crate::realtime::playlist_cmd),
//! [`playlist_local`](crate::realtime::playlist_local),
//! [`playlist_import`](crate::realtime::playlist_import)), persists, and fans
//! out the same `room:snapshot` through the shared fan-out.
//!
//! Player write-backs (`playlist:item:error`, `playlist:item:duration`,
//! `playlist:item:title`), `playlist:select`, `playlist:advance`, and
//! `playlist:preview` stay on the socket.

use axum::{
    Json, Router,
    http::StatusCode,
    response::Response,
    routing::{patch, post},
};
use serde_json::Value;

use crate::routes::http_problem::problem_response;
use crate::schema::playlist::PlaylistStateResponse;
use bakasync_config::ServeConfig;
use bakasync_domain::accounts::AccountRepo;
use bakasync_domain::state::RoomState;
use bakasync_realtime::playlist_cmd::PlaylistCtx;
use bakasync_realtime::playlist_rest::{PlaylistAccess, PlaylistRestError, PlaylistStore};
use bakasync_store::valkey::Store;
use bakasync_ws::WsState;

/// Shared handler state: the room backend, the account backend, the serve
/// config (limits + snapshot flags), and the live socket handles for fan-out.
#[derive(Debug, Clone)]
pub struct PlaylistState<S = Store, A = Store> {
    /// Room backend (Valkey in prod, fake in tests).
    pub rooms: S,
    /// Account backend for the session → caller mapping.
    pub accounts: A,
    /// Copied from [`ServeConfig`] at startup.
    pub serve: ServeConfig,
    /// Live socket handles (fan-out). `None` in unit tests: mutations still
    /// persist but no socket is notified. Production always sets this (see
    /// `main.rs`), so member sockets receive `room:snapshot` no matter which
    /// surface mutated the playlist.
    pub ws: Option<WsState>,
}

impl<S, A> PlaylistState<S, A> {
    /// Build handler state from a room backend, an account backend, and the
    /// serve config.
    pub fn new(rooms: S, accounts: A, serve: ServeConfig) -> Self {
        Self {
            rooms,
            accounts,
            serve,
            ws: None,
        }
    }

    /// Attach the live socket handles so mutations notify member sockets.
    #[must_use]
    pub fn with_ws(mut self, ws: WsState) -> Self {
        self.ws = Some(ws);
        self
    }
}

fn err(status: StatusCode, code: &str, detail: Option<&str>) -> Response {
    problem_response(status, code, detail)
}

/// Failure of one playlist mutation: the small error value handlers render
/// as an RFC 9457 problem (a `Result<_, Response>` would trip
/// `result_large_err`: `Response` is ≥128 bytes).
fn error_response(error: PlaylistRestError) -> Response {
    match error {
        PlaylistRestError::InvalidPayload => err(StatusCode::BAD_REQUEST, "invalid_payload", None),
        PlaylistRestError::RoomNotFound => err(StatusCode::NOT_FOUND, "room_not_found", None),
        PlaylistRestError::ItemNotFound => err(StatusCode::NOT_FOUND, "item_not_found", None),
        PlaylistRestError::PreviewNotFound => err(StatusCode::NOT_FOUND, "preview_not_found", None),
        PlaylistRestError::PlaylistLimit => err(
            StatusCode::CONFLICT,
            "playlist_limit",
            Some("the room playlist is full"),
        ),
        PlaylistRestError::Ssrf(reason) => {
            err(StatusCode::BAD_REQUEST, "ssrf_blocked", Some(&reason))
        }
        PlaylistRestError::Unauthorized(detail) => {
            err(StatusCode::FORBIDDEN, "unauthorized", Some(detail))
        }
        PlaylistRestError::Internal => {
            err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", None)
        }
    }
}

/// Decode a JSON body through a DTO: shape violations are `invalid_payload`,
/// exactly like the WS struct decode was.
fn decode_body<T>(body: Option<Json<Value>>) -> Result<T, PlaylistRestError>
where
    T: serde::de::DeserializeOwned,
{
    match body {
        Some(Json(value)) => {
            serde_json::from_value(value).map_err(|_| PlaylistRestError::InvalidPayload)
        }
        None => Err(PlaylistRestError::InvalidPayload),
    }
}

/// Mutation context for the reducers: actor, clock, configured limits.
fn ctx<'a>(access: &'a PlaylistAccess, now: i64, serve: &'a ServeConfig) -> PlaylistCtx<'a> {
    PlaylistCtx {
        actor_id: Some(access.caller.user_id()),
        now_ms: now,
        playlist_limit: serve.room_playlist_limit,
        action_log_limit: serve.room_action_log_limit,
    }
}

/// Project the playlist slice of a saved state for success bodies.
fn playlist_response(state: &RoomState) -> PlaylistStateResponse {
    PlaylistStateResponse {
        room_id: state.room_id.clone(),
        state: bakasync_ws::schema::s2c::RoomStateView::of(state),
    }
}

mod add;
mod edit;
mod import;

#[cfg(test)]
mod tests;

/// Routes for the playlist REST surface. Mounted under the session layer.
pub fn router<S, A>(state: PlaylistState<S, A>) -> Router
where
    S: PlaylistStore + Clone + Send + Sync + 'static,
    A: AccountRepo + Clone + Send + Sync + 'static,
{
    Router::new()
        .route(
            "/rooms/{id}/playlist/items",
            post(add::add_url_handler::<S, A>),
        )
        .route(
            "/rooms/{id}/playlist/items/local",
            post(add::add_local_handler::<S, A>),
        )
        .route(
            "/rooms/{id}/playlist/items/{itemId}",
            patch(edit::rename_handler::<S, A>).delete(edit::remove_handler::<S, A>),
        )
        .route(
            "/rooms/{id}/playlist/items/{itemId}/retry",
            post(edit::retry_handler::<S, A>),
        )
        .route(
            "/rooms/{id}/playlist/items/{itemId}/move",
            post(edit::move_handler::<S, A>),
        )
        .route(
            "/rooms/{id}/playlist/import",
            post(import::import_handler::<S, A>),
        )
        .with_state(state)
}
