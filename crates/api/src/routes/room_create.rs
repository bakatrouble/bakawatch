//! `POST /api/rooms`: create a room (REST). Creation is no longer a
//! `room:join` side effect: the caller creates here, then joins the returned
//! slug over the socket.
//!
//! Body `{roomId?, identity?}`. `roomId` asks for a custom slug (logged-in
//! callers only); absent or blank gets a random slug. The caller is the
//! session account, or the anonymous `identity` pair when there is no
//! session. Success is `201` with `{roomId}`. Refusals are problems:
//! `400 slug_invalid`, `403 create_forbidden`, `403
//! custom_slug_requires_login`, `409 slug_taken`; no identity is `401
//! unauthenticated`. The business rules live in
//! [`bakawatch_realtime::room::lifecycle::admission`].

use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::post,
};
use tower_sessions::Session;

use crate::ratelimit_layers::room_create_limit;
use crate::routes::http_problem::problem_response;
use bakawatch_auth::caller;
use bakawatch_ratelimit::keys::ClientIpExtractor;
use bakawatch_realtime::config::WsConfig;
use bakawatch_realtime::room::lifecycle::admission::{
    AdmissionError, RejectReason, anonymous_caller, create_room,
};
use bakawatch_schema::http::{CreateRoomRequest, CreateRoomResponse};
use bakawatch_store::Store;

/// Handler state: the connected store and the engine config (the anonymous
/// creation switch).
#[derive(Debug, Clone)]
pub struct RoomCreateState {
    /// The store: slug claims, the live room record, and the SQL registry.
    pub store: Store,
    /// The engine config, built once at startup.
    pub config: WsConfig,
}

impl RoomCreateState {
    /// Build handler state from the store and the engine config.
    #[must_use]
    pub fn new(store: Store, config: WsConfig) -> Self {
        Self { store, config }
    }
}

/// Map an admission refusal or store failure to its problem response.
fn admission_problem(error: &AdmissionError) -> Response {
    match error {
        AdmissionError::Rejected(RejectReason::CreateForbidden) => problem_response(
            StatusCode::FORBIDDEN,
            "create_forbidden",
            Some("room creation is disabled for guests"),
        ),
        AdmissionError::Rejected(RejectReason::CustomSlugRequiresLogin) => problem_response(
            StatusCode::FORBIDDEN,
            "custom_slug_requires_login",
            Some("custom slugs need a login"),
        ),
        AdmissionError::Rejected(RejectReason::SlugInvalid) => problem_response(
            StatusCode::BAD_REQUEST,
            "slug_invalid",
            Some("use 1-128 characters: a-z, 0-9, - or _"),
        ),
        AdmissionError::Rejected(RejectReason::SlugTaken) => problem_response(
            StatusCode::CONFLICT,
            "slug_taken",
            Some("that slug is already taken"),
        ),
        AdmissionError::Store(_)
        | AdmissionError::RoomStore(_)
        | AdmissionError::Registry(_)
        | AdmissionError::Identity(_) => {
            problem_response(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", None)
        }
    }
}

/// Create a room.
/// Logged-in callers may pick a custom slug or take a random one. Anonymous
/// callers (with `identity`) get a random slug while anonymous creation is on.
/// @route POST /api/rooms
/// @tag Rooms
/// @scope http
/// @security sessionCookie
/// @security none
/// @body $CreateRoomRequest "Optional custom slug plus the anonymous owner pair when there is no session"
/// @return 201: $CreateRoomResponse application/json "Room created; join it over the socket"
/// @return 400: $ProblemBody application/problem+json "Custom slug is malformed or reserved"
/// @return 401: $ProblemBody application/problem+json "No session and no anonymous identity"
/// @return 403: $ProblemBody application/problem+json "Creation disabled for guests, or a custom slug from an anonymous caller"
/// @return 409: $ProblemBody application/problem+json "The slug is already claimed"
/// @return 429: $ProblemBody application/problem+json "Over the 120/min per-IP limit"
/// @return 500: $ProblemBody application/problem+json "Store failure"
pub async fn create_room_handler(
    State(state): State<RoomCreateState>,
    session: Session,
    Json(body): Json<CreateRoomRequest>,
) -> Response {
    let Ok(account) = caller::session_caller(&state.store, &session).await else {
        return problem_response(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", None);
    };
    let Some(caller) =
        account.or_else(|| anonymous_caller(body.identity.id(), body.identity.secret()))
    else {
        return problem_response(
            StatusCode::UNAUTHORIZED,
            "unauthenticated",
            Some("a session or an anonymous identity is required"),
        );
    };
    match create_room(
        &state.store,
        &caller,
        body.room_id.as_deref(),
        &state.config,
    )
    .await
    {
        Ok(slug) => (
            StatusCode::CREATED,
            Json(CreateRoomResponse { room_id: slug }),
        )
            .into_response(),
        Err(error) => admission_problem(&error),
    }
}

/// Route for `POST /api/rooms`, mounted under the session layer. The
/// per-IP room-create limit wraps the route.
pub fn router(state: RoomCreateState, client_ip: ClientIpExtractor) -> Router {
    Router::new()
        .route("/rooms", post(create_room_handler))
        .layer(room_create_limit(client_ip))
        .with_state(state)
}
