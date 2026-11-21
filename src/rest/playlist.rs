//! Playlist mutations over REST (`POST/PATCH/DELETE
//! /api/rooms/{id}/playlist/...`).
//!
//! The seven user-driven mutations the socket used to carry — add url, add
//! local, reorder (by item), rename, remove, retry, import — live here now.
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
use tower_sessions::Session;

use super::playlist_access::{
    AuthDeny, PlaylistAccess, PlaylistAuthStore, authorize_playlist_mutation,
};
use super::playlist_store::PlaylistStore;
use super::schema::playlist::PlaylistStateResponse;
use crate::config::ServeConfig;
use crate::http_problem::problem_response;
use crate::realtime::dispatch::snapshot::build_snapshot_value;
use crate::realtime::playlist_cmd::{
    PlaylistCmdError, PlaylistCtx, apply_resolve_error, apply_resolved,
};
use crate::realtime::state::{RoomState, now_ms};
use crate::storage::AccountRepo;
use crate::storage::valkey::Store;
use crate::ws::{FanoutEvent, WsState};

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
#[derive(Debug)]
enum RestError {
    InvalidPayload,
    RoomNotFound,
    ItemNotFound,
    PreviewNotFound,
    PlaylistLimit,
    Ssrf(String),
    Unauthorized(&'static str),
    Internal,
}

impl From<&PlaylistCmdError> for RestError {
    fn from(error: &PlaylistCmdError) -> Self {
        match error {
            PlaylistCmdError::Limit => Self::PlaylistLimit,
            PlaylistCmdError::Ssrf(reason) => Self::Ssrf(reason.clone()),
            PlaylistCmdError::NotFound => Self::ItemNotFound,
            PlaylistCmdError::Unauthorized => {
                Self::Unauthorized("owner or moderator role required for playlist mutations")
            }
            PlaylistCmdError::OutOfRange | PlaylistCmdError::BadPayload => Self::InvalidPayload,
            PlaylistCmdError::SelectLocked => {
                Self::Unauthorized("row clicks never switch the playing item")
            }
        }
    }
}

impl From<AuthDeny> for RestError {
    fn from(deny: AuthDeny) -> Self {
        match deny {
            AuthDeny::Internal => Self::Internal,
            AuthDeny::Unauthorized(detail) => Self::Unauthorized(detail),
        }
    }
}

/// Render a failure as the problem the WS path nacked with: same codes
/// (`invalid_payload`, `playlist_limit`, `ssrf_blocked`, `item_not_found`,
/// `preview_not_found`, `unauthorized`), carried as RFC 9457 problems.
fn error_response(error: RestError) -> Response {
    match error {
        RestError::InvalidPayload => err(StatusCode::BAD_REQUEST, "invalid_payload", None),
        RestError::RoomNotFound => err(StatusCode::NOT_FOUND, "room_not_found", None),
        RestError::ItemNotFound => err(StatusCode::NOT_FOUND, "item_not_found", None),
        RestError::PreviewNotFound => err(StatusCode::NOT_FOUND, "preview_not_found", None),
        RestError::PlaylistLimit => err(
            StatusCode::CONFLICT,
            "playlist_limit",
            Some("the room playlist is full"),
        ),
        RestError::Ssrf(reason) => err(StatusCode::BAD_REQUEST, "ssrf_blocked", Some(&reason)),
        RestError::Unauthorized(detail) => err(StatusCode::FORBIDDEN, "unauthorized", Some(detail)),
        RestError::Internal => err(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", None),
    }
}

/// Decode a JSON body through a DTO: shape violations are `invalid_payload`,
/// exactly like the WS struct decode was.
fn decode_body<T>(body: Option<Json<Value>>) -> Result<T, RestError>
where
    T: serde::de::DeserializeOwned,
{
    match body {
        Some(Json(value)) => serde_json::from_value(value).map_err(|_| RestError::InvalidPayload),
        None => Err(RestError::InvalidPayload),
    }
}

/// Load the room (404/500) and authorize the mutation (403/500). Returns the
/// working state plus the resolved caller.
async fn load_and_authorize<R, A>(
    rooms: &R,
    accounts: &A,
    session: &Session,
    room_id: &str,
    user_id: Option<&str>,
    user_secret: Option<&str>,
) -> Result<(RoomState, PlaylistAccess), RestError>
where
    R: PlaylistAuthStore,
    A: AccountRepo + Clone + Send + Sync + 'static,
{
    let state = rooms
        .load_state(room_id)
        .await
        .map_err(|_| RestError::Internal)?
        .ok_or(RestError::RoomNotFound)?;
    let access =
        authorize_playlist_mutation(rooms, accounts, session, &state, user_id, user_secret).await?;
    Ok((state, access))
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

/// Persist `state` (500 on failure) and fan out its `room:snapshot` to the
/// room's sockets — the same fan-out the WS path emits.
async fn save_and_fanout<R>(
    rooms: &R,
    ws: &Option<WsState>,
    youtube_iframe_default: bool,
    state: &RoomState,
) -> Result<(), RestError>
where
    R: PlaylistStore,
{
    rooms
        .save_state(state)
        .await
        .map_err(|_| RestError::Internal)?;
    if let Some(ws) = ws {
        ws.fanout().publish(FanoutEvent::room(
            &state.room_id,
            build_snapshot_value(state, youtube_iframe_default),
        ));
    }
    Ok(())
}

/// Project the playlist slice of a saved state for success bodies.
fn playlist_response(state: &RoomState) -> PlaylistStateResponse {
    PlaylistStateResponse {
        room_id: state.room_id.clone(),
        playlist: state.playlist.clone(),
        current_index: state.current_index,
        structural_revision: state.structural_revision,
    }
}

/// Run the resolver follow-up for an add/retry item the sync op left
/// `resolving`: resolve, apply the outcome to `state`, persist, and fan out.
/// A backend without a resolver (tests) leaves the item `resolving`. A retry
/// on an item with no source URL (local files) skips the run: the item stays
/// `resolving` until the provider publishes `local-media:ready`.
#[allow(clippy::too_many_arguments)]
async fn finish_resolve<R>(
    rooms: &R,
    ws: &Option<WsState>,
    serve: &ServeConfig,
    state: &mut RoomState,
    actor_id: &str,
    item_id: &str,
    url: &str,
    name: Option<&str>,
) -> Result<(), RestError>
where
    R: PlaylistStore,
{
    if url.trim().is_empty() {
        return Ok(());
    }
    let outcome = rooms.resolve_media(serve, url, name).await;
    let Some(resolved) = outcome else {
        return Ok(());
    };
    let now = now_ms();
    let ctx = PlaylistCtx {
        actor_id: Some(actor_id),
        now_ms: now,
        playlist_limit: serve.room_playlist_limit,
        action_log_limit: serve.room_action_log_limit,
    };
    match resolved {
        Ok(media) => {
            apply_resolved(state, item_id, &media, &ctx).map_err(|_| RestError::Internal)?;
        }
        Err(message) => {
            apply_resolve_error(state, item_id, &message, &ctx).map_err(|_| RestError::Internal)?;
        }
    }
    save_and_fanout(rooms, ws, serve.youtube_iframe_default, state).await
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
            "/api/rooms/{id}/playlist/items",
            post(add::add_url_handler::<S, A>),
        )
        .route(
            "/api/rooms/{id}/playlist/items/local",
            post(add::add_local_handler::<S, A>),
        )
        .route(
            "/api/rooms/{id}/playlist/items/{itemId}",
            patch(edit::rename_handler::<S, A>).delete(edit::remove_handler::<S, A>),
        )
        .route(
            "/api/rooms/{id}/playlist/items/{itemId}/retry",
            post(edit::retry_handler::<S, A>),
        )
        .route(
            "/api/rooms/{id}/playlist/items/{itemId}/move",
            post(edit::move_handler::<S, A>),
        )
        .route(
            "/api/rooms/{id}/playlist/import",
            post(import::import_handler::<S, A>),
        )
        .with_state(state)
}
