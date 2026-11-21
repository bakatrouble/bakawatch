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
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{patch, post},
};
use serde_json::Value;
use tower_sessions::Session;

use super::playlist_access::{
    AuthDeny, PlaylistAccess, PlaylistAuthStore, authorize_playlist_mutation,
};
use super::playlist_store::PlaylistStore;
use super::schema::playlist::{
    AddLocalRequest, AddUrlRequest, ImportRequest, ImportResponse, MoveRequest, PlaylistAuthBody,
    PlaylistStateResponse, RenameRequest,
};
use crate::config::ServeConfig;
use crate::http_problem::problem_response;
use crate::media::proxy::SystemDns;
use crate::realtime::dispatch::snapshot::build_snapshot_value;
use crate::realtime::playlist_cmd::{
    PlaylistCmdError, PlaylistCtx, add_resolving, apply_resolve_error, apply_resolved, remove,
    rename, reorder, retry_reset,
};
use crate::realtime::playlist_import::{authorize_import, import_entries};
use crate::realtime::playlist_live::allowlist;
use crate::realtime::playlist_local::{AddLocalParams, add_local, parse_add_local};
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
            crate::realtime::state::public_slug(state),
            build_snapshot_value(state, youtube_iframe_default),
        ));
    }
    Ok(())
}

/// Project the playlist slice of a saved state for success bodies.
fn playlist_response(state: &RoomState) -> PlaylistStateResponse {
    PlaylistStateResponse {
        room_id: crate::realtime::state::public_slug(state).to_owned(),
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

/// Queue a remote URL.
///
/// SSRF-gated and room-limit enforced through the same reducer the socket
/// ran; the resolver follow-up applies before the response, so the created
/// item already carries its final state.
/// @route POST /api/rooms/{id}/playlist/items
/// @tag Rooms
/// @scope http
/// @security sessionCookie
/// @path-param id: String "Room slug"
/// @body $AddUrlRequest "Remote URL plus the anonymous identity pair when there is no session"
/// @return 201: $PlaylistItem "The created playlist item"
/// @return 400: $ProblemBody application/problem+json "invalid_payload or ssrf_blocked"
/// @return 403: $ProblemBody application/problem+json "unauthorized"
/// @return 404: $ProblemBody application/problem+json "Unknown room or item"
/// @return 409: $ProblemBody application/problem+json "playlist_limit"
/// @return 500: $ProblemBody application/problem+json "Store failure"
pub async fn add_url_handler<S, A>(
    State(state): State<PlaylistState<S, A>>,
    session: Session,
    Path(room_id): Path<String>,
    body: Option<Json<Value>>,
) -> Response
where
    S: PlaylistStore + Clone + Send + Sync + 'static,
    A: AccountRepo + Clone + Send + Sync + 'static,
{
    let req: AddUrlRequest = match decode_body(body) {
        Ok(req) => req,
        Err(error) => return error_response(error),
    };
    let (mut saved, access) = match load_and_authorize(
        &state.rooms,
        &state.accounts,
        &session,
        &room_id,
        req.user_id.as_deref(),
        req.user_secret.as_deref(),
    )
    .await
    {
        Ok(ok) => ok,
        Err(error) => return error_response(error),
    };
    let url = req.url.clone();
    let name = req.name.clone();
    let now = now_ms();
    let item_id = match add_resolving(
        &mut saved,
        &url,
        name.as_deref(),
        &ctx(&access, now, &state.serve),
        &SystemDns,
        &allowlist(&state.serve),
    ) {
        Ok(id) => id,
        Err(error) => return error_response(RestError::from(&error)),
    };
    if let Err(error) = save_and_fanout(
        &state.rooms,
        &state.ws,
        state.serve.youtube_iframe_default,
        &saved,
    )
    .await
    {
        return error_response(error);
    }
    if let Err(error) = finish_resolve(
        &state.rooms,
        &state.ws,
        &state.serve,
        &mut saved,
        access.caller.user_id(),
        &item_id,
        &url,
        name.as_deref(),
    )
    .await
    {
        return error_response(error);
    }
    match saved.playlist.iter().find(|item| item.id == item_id) {
        Some(item) => (
            StatusCode::CREATED,
            Json(serde_json::to_value(item).unwrap_or(Value::Null)),
        )
            .into_response(),
        None => error_response(RestError::Internal),
    }
}

/// Queue a provider-held local file.
///
/// Validated through the same bounds the socket enforced; the item stays
/// `resolving` until the provider publishes `local-media:ready`.
/// @route POST /api/rooms/{id}/playlist/items/local
/// @tag Rooms
/// @scope http
/// @security sessionCookie
/// @path-param id: String "Room slug"
/// @body $AddLocalRequest "Local media descriptor plus the anonymous identity pair when there is no session"
/// @return 201: $PlaylistItem "The created playlist item"
/// @return 400: $ProblemBody application/problem+json "invalid_payload"
/// @return 403: $ProblemBody application/problem+json "unauthorized"
/// @return 404: $ProblemBody application/problem+json "Unknown room"
/// @return 409: $ProblemBody application/problem+json "playlist_limit"
/// @return 500: $ProblemBody application/problem+json "Store failure"
pub async fn add_local_handler<S, A>(
    State(state): State<PlaylistState<S, A>>,
    session: Session,
    Path(room_id): Path<String>,
    body: Option<Json<Value>>,
) -> Response
where
    S: PlaylistStore + Clone + Send + Sync + 'static,
    A: AccountRepo + Clone + Send + Sync + 'static,
{
    let req: AddLocalRequest = match decode_body(body) {
        Ok(req) => req,
        Err(error) => return error_response(error),
    };
    let (mut saved, access) = match load_and_authorize(
        &state.rooms,
        &state.accounts,
        &session,
        &room_id,
        req.user_id.as_deref(),
        req.user_secret.as_deref(),
    )
    .await
    {
        Ok(ok) => ok,
        Err(error) => return error_response(error),
    };
    let params = AddLocalParams {
        local_media_id: req.local_media_id.clone(),
        name: req.name.clone(),
        mime_type: req.mime_type.clone(),
        size_bytes: req.size_bytes,
        duration_seconds: req.duration_seconds,
    };
    let parsed = match parse_add_local(&params) {
        Ok(parsed) => parsed,
        Err(error) => return error_response(RestError::from(&error)),
    };
    let now = now_ms();
    let item_id = match add_local(
        &mut saved,
        &parsed,
        access.caller.user_id(),
        &ctx(&access, now, &state.serve),
    ) {
        Ok(id) => id,
        Err(error) => return error_response(RestError::from(&error)),
    };
    if let Err(error) = save_and_fanout(
        &state.rooms,
        &state.ws,
        state.serve.youtube_iframe_default,
        &saved,
    )
    .await
    {
        return error_response(error);
    }
    match saved.playlist.iter().find(|item| item.id == item_id) {
        Some(item) => (
            StatusCode::CREATED,
            Json(serde_json::to_value(item).unwrap_or(Value::Null)),
        )
            .into_response(),
        None => error_response(RestError::Internal),
    }
}

/// Rename a playlist item by id (blank names rejected).
/// @route PATCH /api/rooms/{id}/playlist/items/{itemId}
/// @tag Rooms
/// @scope http
/// @security sessionCookie
/// @path-param id: String "Room slug"
/// @path-param itemId: String "Playlist item id"
/// @body $RenameRequest "New display name plus the anonymous identity pair when there is no session"
/// @return 200: $PlaylistStateResponse "The updated playlist state"
/// @return 400: $ProblemBody application/problem+json "invalid_payload"
/// @return 403: $ProblemBody application/problem+json "unauthorized"
/// @return 404: $ProblemBody application/problem+json "Unknown room or item"
/// @return 500: $ProblemBody application/problem+json "Store failure"
pub async fn rename_handler<S, A>(
    State(state): State<PlaylistState<S, A>>,
    session: Session,
    Path((room_id, item_id)): Path<(String, String)>,
    body: Option<Json<Value>>,
) -> Response
where
    S: PlaylistStore + Clone + Send + Sync + 'static,
    A: AccountRepo + Clone + Send + Sync + 'static,
{
    let req: RenameRequest = match decode_body(body) {
        Ok(req) => req,
        Err(error) => return error_response(error),
    };
    let (mut saved, access) = match load_and_authorize(
        &state.rooms,
        &state.accounts,
        &session,
        &room_id,
        req.user_id.as_deref(),
        req.user_secret.as_deref(),
    )
    .await
    {
        Ok(ok) => ok,
        Err(error) => return error_response(error),
    };
    let now = now_ms();
    if let Err(error) = rename(
        &mut saved,
        &item_id,
        &req.name,
        &ctx(&access, now, &state.serve),
    ) {
        return error_response(RestError::from(&error));
    }
    if let Err(error) = save_and_fanout(
        &state.rooms,
        &state.ws,
        state.serve.youtube_iframe_default,
        &saved,
    )
    .await
    {
        return error_response(error);
    }
    (StatusCode::OK, Json(playlist_response(&saved))).into_response()
}

/// Remove a playlist item by id, keeping `currentIndex` valid.
/// @route DELETE /api/rooms/{id}/playlist/items/{itemId}
/// @tag Rooms
/// @scope http
/// @security sessionCookie
/// @path-param id: String "Room slug"
/// @path-param itemId: String "Playlist item id"
/// @body $PlaylistAuthBody "The anonymous identity pair when there is no session"
/// @return 200: $PlaylistStateResponse "The updated playlist state"
/// @return 400: $ProblemBody application/problem+json "invalid_payload"
/// @return 403: $ProblemBody application/problem+json "unauthorized"
/// @return 404: $ProblemBody application/problem+json "Unknown room or item"
/// @return 500: $ProblemBody application/problem+json "Store failure"
pub async fn remove_handler<S, A>(
    State(state): State<PlaylistState<S, A>>,
    session: Session,
    Path((room_id, item_id)): Path<(String, String)>,
    body: Option<Json<Value>>,
) -> Response
where
    S: PlaylistStore + Clone + Send + Sync + 'static,
    A: AccountRepo + Clone + Send + Sync + 'static,
{
    let req: PlaylistAuthBody = match decode_body(body) {
        Ok(req) => req,
        Err(error) => return error_response(error),
    };
    let (mut saved, access) = match load_and_authorize(
        &state.rooms,
        &state.accounts,
        &session,
        &room_id,
        req.user_id.as_deref(),
        req.user_secret.as_deref(),
    )
    .await
    {
        Ok(ok) => ok,
        Err(error) => return error_response(error),
    };
    let now = now_ms();
    if let Err(error) = remove(&mut saved, &item_id, &ctx(&access, now, &state.serve)) {
        return error_response(RestError::from(&error));
    }
    if let Err(error) = save_and_fanout(
        &state.rooms,
        &state.ws,
        state.serve.youtube_iframe_default,
        &saved,
    )
    .await
    {
        return error_response(error);
    }
    (StatusCode::OK, Json(playlist_response(&saved))).into_response()
}

/// Reset an item to `resolving` so the resolver runs again.
/// @route POST /api/rooms/{id}/playlist/items/{itemId}/retry
/// @tag Rooms
/// @scope http
/// @security sessionCookie
/// @path-param id: String "Room slug"
/// @path-param itemId: String "Playlist item id"
/// @body $PlaylistAuthBody "The anonymous identity pair when there is no session"
/// @return 200: $PlaylistStateResponse "The updated playlist state"
/// @return 400: $ProblemBody application/problem+json "invalid_payload"
/// @return 403: $ProblemBody application/problem+json "unauthorized"
/// @return 404: $ProblemBody application/problem+json "Unknown room or item"
/// @return 500: $ProblemBody application/problem+json "Store failure"
pub async fn retry_handler<S, A>(
    State(state): State<PlaylistState<S, A>>,
    session: Session,
    Path((room_id, item_id)): Path<(String, String)>,
    body: Option<Json<Value>>,
) -> Response
where
    S: PlaylistStore + Clone + Send + Sync + 'static,
    A: AccountRepo + Clone + Send + Sync + 'static,
{
    let req: PlaylistAuthBody = match decode_body(body) {
        Ok(req) => req,
        Err(error) => return error_response(error),
    };
    let (mut saved, access) = match load_and_authorize(
        &state.rooms,
        &state.accounts,
        &session,
        &room_id,
        req.user_id.as_deref(),
        req.user_secret.as_deref(),
    )
    .await
    {
        Ok(ok) => ok,
        Err(error) => return error_response(error),
    };
    let now = now_ms();
    if let Err(error) = retry_reset(&mut saved, &item_id, &ctx(&access, now, &state.serve)) {
        return error_response(RestError::from(&error));
    }
    let (url, name) = saved
        .playlist
        .iter()
        .find(|item| item.id == item_id)
        .map(|item| (item.source_url.clone(), Some(item.name.clone())))
        .unwrap_or_default();
    if let Err(error) = save_and_fanout(
        &state.rooms,
        &state.ws,
        state.serve.youtube_iframe_default,
        &saved,
    )
    .await
    {
        return error_response(error);
    }
    if let Err(error) = finish_resolve(
        &state.rooms,
        &state.ws,
        &state.serve,
        &mut saved,
        access.caller.user_id(),
        &item_id,
        &url,
        name.as_deref(),
    )
    .await
    {
        return error_response(error);
    }
    (StatusCode::OK, Json(playlist_response(&saved))).into_response()
}

/// Move an item within the playlist by id.
/// @route POST /api/rooms/{id}/playlist/items/{itemId}/move
/// @tag Rooms
/// @scope http
/// @security sessionCookie
/// @path-param id: String "Room slug"
/// @path-param itemId: String "Playlist item id"
/// @body $MoveRequest "Destination index plus the anonymous identity pair when there is no session"
/// @return 200: $PlaylistStateResponse "The updated playlist state"
/// @return 400: $ProblemBody application/problem+json "invalid_payload"
/// @return 403: $ProblemBody application/problem+json "unauthorized"
/// @return 404: $ProblemBody application/problem+json "Unknown room or item"
/// @return 500: $ProblemBody application/problem+json "Store failure"
pub async fn move_handler<S, A>(
    State(state): State<PlaylistState<S, A>>,
    session: Session,
    Path((room_id, item_id)): Path<(String, String)>,
    body: Option<Json<Value>>,
) -> Response
where
    S: PlaylistStore + Clone + Send + Sync + 'static,
    A: AccountRepo + Clone + Send + Sync + 'static,
{
    let req: MoveRequest = match decode_body(body) {
        Ok(req) => req,
        Err(error) => return error_response(error),
    };
    let (mut saved, access) = match load_and_authorize(
        &state.rooms,
        &state.accounts,
        &session,
        &room_id,
        req.user_id.as_deref(),
        req.user_secret.as_deref(),
    )
    .await
    {
        Ok(ok) => ok,
        Err(error) => return error_response(error),
    };
    let from = match saved.playlist.iter().position(|item| item.id == item_id) {
        Some(index) => index,
        None => return error_response(RestError::ItemNotFound),
    };
    let to = match usize::try_from(req.to_index) {
        Ok(to) => to,
        Err(_) => return error_response(RestError::InvalidPayload),
    };
    let now = now_ms();
    if let Err(error) = reorder(&mut saved, from, to, &ctx(&access, now, &state.serve)) {
        return error_response(RestError::from(&error));
    }
    if let Err(error) = save_and_fanout(
        &state.rooms,
        &state.ws,
        state.serve.youtube_iframe_default,
        &saved,
    )
    .await
    {
        return error_response(error);
    }
    (StatusCode::OK, Json(playlist_response(&saved))).into_response()
}

/// Import preview entries into the playlist.
///
/// The same per-entry outcome the socket answered with: unknown ids are
/// skipped, duplicates and full playlists spill to `skipped`, unavailable or
/// rejected entries land in `failed`. The room gets `room:snapshot` through
/// the shared fan-out.
/// @route POST /api/rooms/{id}/playlist/import
/// @tag Rooms
/// @scope http
/// @security sessionCookie
/// @path-param id: String "Room slug"
/// @body $ImportRequest "Preview id and entry ids plus the anonymous identity pair when there is no session"
/// @return 200: $ImportResponse "The per-entry import outcome"
/// @return 400: $ProblemBody application/problem+json "invalid_payload"
/// @return 403: $ProblemBody application/problem+json "unauthorized"
/// @return 404: $ProblemBody application/problem+json "Unknown room or preview"
/// @return 500: $ProblemBody application/problem+json "Store failure"
pub async fn import_handler<S, A>(
    State(state): State<PlaylistState<S, A>>,
    session: Session,
    Path(room_id): Path<String>,
    body: Option<Json<Value>>,
) -> Response
where
    S: PlaylistStore + Clone + Send + Sync + 'static,
    A: AccountRepo + Clone + Send + Sync + 'static,
{
    let req: ImportRequest = match decode_body(body) {
        Ok(req) => req,
        Err(error) => return error_response(error),
    };
    // Validate through the same parser the socket used (preview id
    // non-empty, entry ids an array of strings): the envelope `type` is
    // filled in here because REST has no wire type.
    let (preview_id, entry_ids) =
        match crate::realtime::playlist_import::parse_import_payload_value(&serde_json::json!({
            "type": "playlist:import",
            "previewId": req.preview_id,
            "entryIds": req.entry_ids,
        })) {
            Some(parsed) => parsed,
            None => return error_response(RestError::InvalidPayload),
        };
    let (mut saved, access) = match load_and_authorize(
        &state.rooms,
        &state.accounts,
        &session,
        &room_id,
        req.user_id.as_deref(),
        req.user_secret.as_deref(),
    )
    .await
    {
        Ok(ok) => ok,
        Err(error) => return error_response(error),
    };
    let record = match state.rooms.load_preview(&preview_id).await {
        Ok(Some(record)) => record,
        Ok(None) => return error_response(RestError::PreviewNotFound),
        Err(_) => return error_response(RestError::Internal),
    };
    if authorize_import(&record, &room_id, access.caller.user_id()).is_err() {
        return error_response(RestError::Unauthorized(
            "preview belongs to another room or caller",
        ));
    }
    let now = now_ms();
    let outcome = import_entries(
        &mut saved,
        &record,
        &entry_ids,
        &ctx(&access, now, &state.serve),
        &SystemDns,
        &allowlist(&state.serve),
    );
    if let Err(error) = save_and_fanout(
        &state.rooms,
        &state.ws,
        state.serve.youtube_iframe_default,
        &saved,
    )
    .await
    {
        return error_response(error);
    }
    let body = ImportResponse {
        added: outcome
            .added
            .iter()
            .map(|item| crate::ws::schema::s2c_media::AddedItemView {
                entry_id: item.entry_id.clone(),
                item_id: item.item_id.clone(),
            })
            .collect(),
        skipped: outcome
            .skipped
            .iter()
            .map(|issue| crate::ws::schema::s2c_media::EntryIssueView {
                entry_id: issue.entry_id.clone(),
                reason: issue.reason.clone(),
            })
            .collect(),
        failed: outcome
            .failed
            .iter()
            .map(|issue| crate::ws::schema::s2c_media::EntryIssueView {
                entry_id: issue.entry_id.clone(),
                reason: issue.reason.clone(),
            })
            .collect(),
    };
    (StatusCode::OK, Json(body)).into_response()
}

/// Routes for the playlist REST surface. Mounted under the session layer.
pub fn router<S, A>(state: PlaylistState<S, A>) -> Router
where
    S: PlaylistStore + Clone + Send + Sync + 'static,
    A: AccountRepo + Clone + Send + Sync + 'static,
{
    Router::new()
        .route(
            "/api/rooms/{id}/playlist/items",
            post(add_url_handler::<S, A>),
        )
        .route(
            "/api/rooms/{id}/playlist/items/local",
            post(add_local_handler::<S, A>),
        )
        .route(
            "/api/rooms/{id}/playlist/items/{itemId}",
            patch(rename_handler::<S, A>).delete(remove_handler::<S, A>),
        )
        .route(
            "/api/rooms/{id}/playlist/items/{itemId}/retry",
            post(retry_handler::<S, A>),
        )
        .route(
            "/api/rooms/{id}/playlist/items/{itemId}/move",
            post(move_handler::<S, A>),
        )
        .route(
            "/api/rooms/{id}/playlist/import",
            post(import_handler::<S, A>),
        )
        .with_state(state)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reducer_errors_map_to_ws_nack_codes() {
        use axum::body::to_bytes;

        fn code(error: &PlaylistCmdError) -> (u16, &'static str) {
            let response = error_response(RestError::from(error));
            let status = response.status().as_u16();
            let body = tokio::runtime::Builder::new_current_thread()
                .build()
                .expect("runtime")
                .block_on(to_bytes(response.into_body(), 64 * 1024))
                .expect("body reads");
            let value: Value = serde_json::from_slice(&body).expect("json");
            let code = match error {
                PlaylistCmdError::Limit => "playlist_limit",
                PlaylistCmdError::Ssrf(_) => "ssrf_blocked",
                PlaylistCmdError::NotFound => "item_not_found",
                PlaylistCmdError::OutOfRange | PlaylistCmdError::BadPayload => "invalid_payload",
                PlaylistCmdError::Unauthorized | PlaylistCmdError::SelectLocked => "unauthorized",
            };
            assert_eq!(value["error"], code);
            assert_eq!(value["type"], format!("bakasync:problem:{code}"));
            (status, code)
        }

        assert_eq!(
            code(&PlaylistCmdError::Limit),
            (409, "playlist_limit"),
            "limit conflicts"
        );
        assert_eq!(
            code(&PlaylistCmdError::Ssrf("private".to_owned())),
            (400, "ssrf_blocked"),
            "ssrf rejects the URL"
        );
        assert_eq!(
            code(&PlaylistCmdError::NotFound),
            (404, "item_not_found"),
            "unknown item 404s"
        );
        assert_eq!(
            code(&PlaylistCmdError::OutOfRange),
            (400, "invalid_payload"),
            "out-of-range move is a bad payload"
        );
        assert_eq!(
            code(&PlaylistCmdError::BadPayload),
            (400, "invalid_payload"),
            "blank rename is a bad payload"
        );
        assert_eq!(
            code(&PlaylistCmdError::Unauthorized),
            (403, "unauthorized"),
            "role denials stay 403"
        );
    }

    #[test]
    fn malformed_bodies_decode_to_invalid_payload() {
        fn is_invalid<T>(result: Result<T, RestError>) -> bool {
            matches!(result, Err(RestError::InvalidPayload))
        }

        assert!(is_invalid::<AddUrlRequest>(decode_body(Some(Json(
            serde_json::json!({"url": 42})
        )))));
        assert!(is_invalid::<RenameRequest>(decode_body(None)));
        assert!(
            is_invalid::<MoveRequest>(decode_body(Some(Json(serde_json::json!({"toIndex": -1}))))),
            "negative index is not a u64"
        );
        assert!(
            is_invalid::<ImportRequest>(decode_body(Some(Json(
                serde_json::json!({"previewId": "p"})
            )))),
            "entryIds is required"
        );
    }

    #[test]
    fn denials_render_403_unauthorized_problems() {
        use axum::body::to_bytes;

        let response = error_response(RestError::from(AuthDeny::Unauthorized("nope")));
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert_eq!(
            response.headers()["content-type"],
            crate::http_problem::PROBLEM_CONTENT_TYPE
        );
        let body = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("runtime")
            .block_on(to_bytes(response.into_body(), 64 * 1024))
            .expect("body reads");
        let value: Value = serde_json::from_slice(&body).expect("json");
        assert_eq!(value["error"], "unauthorized");
        assert_eq!(value["type"], "bakasync:problem:unauthorized");
        assert_eq!(value["status"], 403);
    }
}
