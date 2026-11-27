//! Playlist mutations over REST (`POST/PATCH/DELETE
//! /api/rooms/{id}/playlist/...`).
//!
//! The user-driven mutations — add url, add local, reorder (by item),
//! remove, retry, move, import — live here.
//! Each handler loads the room, authorizes through
//! [`authorize_playlist_mutation`](super::playlist_access::authorize_playlist_mutation)
//! (session account or anonymous pair, owner-or-moderator via the shared
//! gate), runs the same pure reducer the WS path ran
//! ([`playlist_cmd`](bakawatch_realtime::playlist::cmd),
//! [`playlist_local`](bakawatch_realtime::playlist::local),
//! [`playlist_import`](bakawatch_realtime::playlist::import)), persists, and fans
//! out the same `room:snapshot` through the shared fan-out.
//!
//! Player write-backs (`playlist:item:error`, `playlist:item:duration`,
//! `playlist:item:title`), `playlist:select`, `playlist:advance`, and
//! `playlist:preview` stay on the socket.

use axum::{
    Json, Router,
    extract::{FromRequest, Request, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{delete, post},
};
use serde::de::DeserializeOwned;

use crate::routes::http_problem::{normalize_error_response, problem_response};
use bakawatch_realtime::config::WsConfig;
use bakawatch_realtime::hub::RoomHub;
use bakawatch_realtime::playlist::rest::PlaylistRestError;
use bakawatch_schema::http::PlaylistStateResponse;
use bakawatch_schema::room::RoomState;
use bakawatch_store::Store;

/// Handler state: the connected store, the engine config (limits and snapshot
/// flags), and the live socket handles for fan-out.
#[derive(Debug, Clone)]
pub struct PlaylistState {
    /// The store: the live room record (playlist pipeline) and accounts.
    pub store: Store,
    /// The engine config (limits and snapshot flags), built once at startup.
    pub ws_config: WsConfig,
    /// Live socket handles (fan-out). `None` in unit tests: mutations still
    /// persist but no socket is notified. Production always sets this (see
    /// `main.rs`), so member sockets receive `room:snapshot` no matter which
    /// surface mutated the playlist.
    pub hub: Option<RoomHub>,
}

impl PlaylistState {
    /// Build handler state from the store and the engine config.
    #[must_use]
    pub fn new(store: Store, ws_config: WsConfig) -> Self {
        Self {
            store,
            ws_config,
            hub: None,
        }
    }

    /// Attach the live socket handles so mutations notify member sockets.
    #[must_use]
    pub fn with_hub(mut self, hub: RoomHub) -> Self {
        self.hub = Some(hub);
        self
    }
}

fn err(status: StatusCode, code: &str, detail: Option<&str>) -> Response {
    problem_response(status, code, detail)
}

/// Failure of one playlist mutation: the small error value handlers render
/// as an RFC 9457 problem (a `Result<_, Response>` would trip
/// `result_large_err`: `Response` is ≥128 bytes).
#[must_use]
pub fn error_response(error: PlaylistRestError) -> Response {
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
        PlaylistRestError::PreviewRequired => err(
            StatusCode::CONFLICT,
            "playlist_preview_required",
            Some("the link names a series or season: preview it to import its episodes"),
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

/// A JSON request body decoded into `T`, with the playlist wire answers:
///
/// - no body (no `Content-Type`) and a body that does not decode into `T`
///   (shape or range) are `invalid_payload`, the same as the WS struct
///   decode was;
/// - a body that is not JSON, and a wrong `Content-Type`, keep axum's own
///   rejection, answered through the problem layer (`bad_request`,
///   `unsupported_media_type`).
///
/// `Option<Json<T>>` gives the missing-body case; its rejections are the
/// other two classes, so this type only maps `JsonDataError` (the shape
/// class) onto `invalid_payload`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaylistBody<T>(pub T);

impl<S, T> FromRequest<S> for PlaylistBody<T>
where
    S: Send + Sync,
    T: DeserializeOwned,
{
    type Rejection = Response;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        match Option::<Json<T>>::from_request(req, state).await {
            Ok(Some(Json(value))) => Ok(Self(value)),
            Ok(None) | Err(JsonRejection::JsonDataError(_)) => {
                Err(error_response(PlaylistRestError::InvalidPayload))
            }
            Err(rejection) => Err(normalize_error_response(rejection.into_response())),
        }
    }
}

/// Project the playlist slice of a saved state for success bodies.
fn playlist_response(state: &RoomState) -> PlaylistStateResponse {
    PlaylistStateResponse {
        room_id: state.room_id.clone(),
        state: bakawatch_schema::shared::RoomStateView::of(state),
    }
}

mod add;
mod edit;
mod import;

/// Routes for the playlist REST surface. Mounted under the session layer.
pub fn router(state: PlaylistState) -> Router {
    Router::new()
        .route("/rooms/{id}/playlist/items", post(add::add_url_handler))
        .route(
            "/rooms/{id}/playlist/items/local",
            post(add::add_local_handler),
        )
        .route(
            "/rooms/{id}/playlist/items/{itemId}",
            delete(edit::remove_handler),
        )
        .route(
            "/rooms/{id}/playlist/items/{itemId}/retry",
            post(edit::retry_handler),
        )
        .route(
            "/rooms/{id}/playlist/items/{itemId}/move",
            post(edit::move_handler),
        )
        .route("/rooms/{id}/playlist/import", post(import::import_handler))
        .with_state(state)
}
