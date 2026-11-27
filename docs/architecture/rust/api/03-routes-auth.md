# API routes: account, admin and OIDC

Modules: `routes/auth.rs`, `routes/me.rs`, `routes/my_rooms.rs`,
`routes/account_routes.rs`, `routes/account_display.rs`,
`routes/account_delete.rs`, `routes/admin.rs`, `routes/admin_rooms.rs`,
`routes/oidc_routes.rs`, `routes/oidc_link.rs`.

All of these are mounted inside `app.rs::auth_group` and therefore under the
`bakawatch_session` cookie layer. The procedures they call live in
`crates/auth/src/` (see `../auth/`).

| Module | Dependencies |
| --- | --- |
| `auth.rs` | `axum`, `tower_sessions`, `crate::routes::http_problem`, `bakawatch_auth::{config, local::{effective_password_min, flow}}`, `bakawatch_schema::http`, `bakawatch_store` |
| `me.rs` | `axum`, `tower_sessions`, `http_problem`, `bakawatch_auth::{config, account}`, `bakawatch_schema::http`, `bakawatch_store` |
| `my_rooms.rs` | `axum`, `serde_json`, `tower_sessions`, `super::admin`, `bakawatch_auth::caller`, `bakawatch_realtime::listing::owned_rooms`, `bakawatch_schema::http`, `bakawatch_store` |
| `account_routes.rs` | `axum`, `tower_sessions`, `http_problem`, `super::auth::AuthConfig`, `bakawatch_auth::{account::ChangeError, session::store::ValkeySessionStore}`, `bakawatch_schema::http`, `bakawatch_store` (re-exports `bakawatch_store::password::TRACK_SESSION_SCRIPT`) |
| `account_display.rs` | `axum`, `tower_sessions`, `super::account_routes`, `http_problem`, `bakawatch_auth::account::DisplayNameError`, `bakawatch_schema::http::DisplayNameBody` |
| `account_delete.rs` | `axum`, `tower_sessions`, `bakawatch_schema::http`, `bakawatch_auth::account::DeleteError`, `super::account_routes`, `http_problem` |
| `admin.rs` | `axum`, `tower_sessions`, `http_problem`, `bakawatch_auth::admin`, `bakawatch_schema::http`, `bakawatch_store` |
| `admin_rooms.rs` | `axum`, `serde_json`, `super::admin`, `bakawatch_realtime::listing::admin_rooms`, `bakawatch_schema::http::{AdminRoomRow, ListQuery, admin::ADMIN_LIST_MAX_LIMIT}` |
| `oidc_routes.rs` | `axum`, `tower_sessions`, `super::oidc_link`, `http_problem`, `bakawatch_auth::{config, oidc::{complete, flow::OidcConfig, provider::OidcFailure}}`, `bakawatch_schema::http::{AuthUser, CallbackQuery}`, `bakawatch_store` |
| `oidc_link.rs` | `axum`, `tower_sessions`, `bakawatch_schema::http::{UnlinkResponse, ProviderSelect}`, `bakawatch_auth::oidc::complete`, `bakawatch_store::identities::OIDC_PROVIDER`, `super::oidc_routes` |

## `routes/auth.rs` — local register / login / logout / policy

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `INVALID_CREDENTIALS` | `pub const &str = "invalid_credentials"` | Shared code for unknown user and wrong password. | — |
| `AuthConfig` | `#[derive(Debug, Clone)] pub struct` | `local_auth_enabled: bool`, `password_min_length: u32`. | — |
| `impl From<&AuthArgs> for AuthConfig` | `fn from(cfg: &AuthArgs) -> Self` | Copies those two fields. | None. |
| `AuthState` | `#[derive(Debug, Clone)] pub struct` | `store: Store`, `config: AuthConfig`. | — |
| `AuthState::new` | `pub fn new(store: Store, config: AuthConfig) -> Self` | Constructor. | None. |
| `AuthResponse` | `pub type = Response` | Handler result type (JSON success or problem). | — |
| `ok` | `fn ok<T: Serialize>(status: StatusCode, body: T) -> AuthResponse` (private) | JSON body with a status. | Serialization happens on the way out via `Json`. |
| `err` | `fn err(status: StatusCode, code: &str, message: &str) -> AuthResponse` (private) | Problem body with a detail. | None. |
| `internal_error` | `fn internal_error() -> AuthResponse` (private) | 500 `internal_error`, `authentication backend unavailable`. | None. |
| `client_ip` | `fn client_ip(resolver: &ClientIpExtractor, client: &ClientIp, headers: &HeaderMap) -> String` (private) | Resolved client address as a string (peer, or the forwarded client behind a trusted proxy); `"unknown"` when it cannot be resolved (throttled under that bucket). | None. |
| `ClientIp` | `pub struct ClientIp(pub Option<IpAddr>)` | Extractor that never rejects; the socket peer via `peer_ip` (`ConnectInfo`). | — |
| `impl FromRequestParts<S> for ClientIp` | `async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Infallible>` | Reads the extension. | Infallible. |
| `register` | `pub async fn register(State(state): State<AuthState>, session: Session, Json(body): Json<Credentials>) -> AuthResponse` | Calls `flow::register`; `201` with `AuthUser` on success. | Creates the account and the session; hashes the password off-thread; audit log line. Errors: 403 disabled, 400 invalid username / short password, 409 taken, 500 backend. |
| `login` | `pub async fn login(State(state): State<AuthState>, session: Session, client: ClientIp, headers: HeaderMap, Json(body): Json<Credentials>) -> AuthResponse` | Calls `flow::login` with the resolved client IP (`AuthState::client_ip`, default trusts no proxy). `200` with `AuthUser`. | Throttle check, password verify off-thread, session login; failure counters recorded. Errors: 401 uniform, 403 disabled, 429 with `Retry-After`, 500. |
| `logout` | `pub async fn logout(State(state): State<AuthState>, session: Session) -> AuthResponse` | Destroys the session; `200 {ok:true}`. | Deletes the session record; audit log line. Errors: 403 when local auth is off, 500 on store failure. |
| `register_refusal_response` | `fn register_refusal_response(refusal: RegisterRefusal) -> AuthResponse` (private) | Maps `RegisterRefusal` to status+code: `Disabled` 403 `local_auth_disabled`, `InvalidUsername` 400 `invalid_username`, `PasswordTooShort` 400 `password_too_short`, `NameTaken` 409 `username_taken`, `Internal` 500. | None. |
| `login_refusal_response` | `fn login_refusal_response(refusal: LoginRefusal) -> AuthResponse` (private) | Maps `LoginRefusal`: `Disabled` 403, `Throttled` 429 `too_many_attempts` + `Retry-After`, `InvalidCredentials` 401 `invalid_credentials`, `AccountDisabled` 403 `account_disabled`, `Internal` 500. | Builds a header value for `Retry-After` (falls back to `"60"`). |
| `uniform_denial` | `fn uniform_denial() -> AuthResponse` (private) | The 401 `invalid_credentials` body. | None. |
| `policy` | `pub async fn policy(State(state): State<AuthState>) -> Json<AuthPolicy>` | `200` with the effective minimum password length. | None; no session needed. |
| `router` | `pub fn router(state: AuthState) -> Router` | `/auth/register` POST, `/auth/login` POST, `/auth/logout` POST, `/auth/policy` GET. | None. |

## `routes/me.rs` — `GET /api/me`

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `MeConfig` | `pub struct` | `allow_anonymous: bool`. | — |
| `impl From<&AuthArgs> for MeConfig` | `fn from(cfg) -> Self` | Copies `allow_anonymous`. | None. |
| `MeState` | `#[derive(Debug, Clone)] pub struct` | `store`, `config`. | — |
| `MeState::new` | `pub fn new(store: Store, config: MeConfig) -> Self` | Constructor. | None. |
| `me` | `pub async fn me(State(state): State<MeState>, session: Session) -> Response` | Calls `bakawatch_auth::account::me_view`; `200 MeResponse` with `{user, loginMethods, canCreateRooms, canChooseSlug}`. | Reads account + identities. Errors: 500 `internal_error`. |
| `backend_unavailable` | `fn backend_unavailable() -> Response` (private) | 500 problem. | None. |
| `router` | `pub fn router(state: MeState) -> Router` | `/me` GET. | None. |

## `routes/my_rooms.rs` — `GET /api/me/rooms`

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `MyRoomsState` | `#[derive(Debug, Clone)] pub struct` | `store: Store`. | — |
| `MyRoomsState::new` | `pub fn new(store: Store) -> Self` | Constructor. | None. |
| `list_my_rooms` | `pub async fn list_my_rooms(State(state): State<MyRoomsState>, session: Session) -> Response` | Resolves the session account (`caller::session_account`), reads `owned_room_cards(store, uid, MY_ROOMS_MAX=200)`, answers `200 {"rooms": [MyRoomRow]}` sorted newest first by the store. | Reads rooms and live records. Errors: 401 `unauthenticated` for anonymous/unknown/disabled, 500 `internal_error`. |
| `row_of` | `fn row_of(card: RoomCard) -> MyRoomRow` (private) | Maps a card: room id, display name, created at, has-password, permanent, default join role, current item `{name, thumbnailUrl}`, viewer count. | None. |
| `router` | `pub fn router(state: MyRoomsState) -> Router` | `/me/rooms` GET. | None. |

## `routes/account_routes.rs` — password change and the account router

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `TRACK_SESSION_SCRIPT` | `pub use bakawatch_store::password::TRACK_SESSION_SCRIPT` | Re-exported session-tracking Lua script. | — |
| `PasswordState` | `#[derive(Debug, Clone)] pub struct` | `store: Store`, `sessions: ValkeySessionStore`, `config: AuthConfig`. | — |
| `PasswordState::new` | `pub fn new(store: Store, sessions: ValkeySessionStore, config: AuthConfig) -> Self` | Constructor. | None. |
| `err` | `pub(crate) fn err(status, code, message) -> Response` | Problem body helper shared with the sibling modules. | None. |
| `internal_error` | `pub(crate) fn internal_error() -> Response` | 500 `internal_error`. | None. |
| `internal_error_response` | `pub(crate) fn internal_error_response() -> Response` | Alias used by `account_display`/`account_delete`. | None. |
| `unauthenticated_response` | `pub(crate) fn unauthenticated_response() -> Response` | 401 `unauthenticated`. | None. |
| `change_error_response` | `fn change_error_response(&ChangeError) -> Response` (private) | Maps `ChangeError`: 401 unauth, 400 `current_password_required`, 403 `invalid_current_password`, 400 `password_too_short`, 500. | None. |
| `change_password` | `pub async fn change_password(State(state): State<PasswordState>, session: Session, Json(body): Json<PasswordRequest>) -> Response` | `204` on success. Calls `bakawatch_auth::account::change_password`. | Writes the new argon2id hash, deletes every other session of the user, re-tracks the current one, audit log line. Errors: 403 `local_auth_disabled` when off, plus the mapping above. |
| `router` | `pub fn router(state: PasswordState) -> Router` | `/account/password` POST, `/account/display-name` POST (`account_display::set_display_name`), `/account` DELETE (`account_delete::delete_account`). | None. |

## `routes/account_display.rs` — `POST /api/account/display-name`

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `invalid` | `fn invalid(code: &str, message: &str) -> Response` (private) | 400 problem. | None. |
| `set_display_name` | `pub async fn set_display_name(State(state): State<PasswordState>, session: Session, Json(body): Json<DisplayNameBody>) -> Response` | Stores the trimmed name (`null` clears); `200` with the stored value. Calls `bakawatch_auth::account::set_display_name`. | Writes the account row; audit log line. Errors: 401, 400 `invalid_display_name` (too long / control characters), 500. |

## `routes/account_delete.rs` — `DELETE /api/account`

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `err` | `fn err(status, code, message) -> Response` (private) | Problem helper. | None. |
| `delete_error_response` | `fn delete_error_response(DeleteError) -> Response` (private) | Maps: 401; 400 `current_password_required`; 403 `invalid_current_password`; 403 `confirmation_mismatch`; `OwnedRooms(rooms)` → 400 `owned_rooms` problem with a `rooms` member built through `problem_response_typed`; 500. | None. |
| `delete_account` | `pub async fn delete_account(State(state): State<PasswordState>, session: Session, body: Option<Json<DeleteAccountRequest>>) -> Response` | Optional body `{currentPassword?, typedUsername?}`. `200 {ok:true}` on success. Calls `bakawatch_auth::account::delete_account`. | Refuses while the account owns rooms; deletes sessions, the account row, name key and identities; deletes the cookie session; audit log line with the hashed uid. |

## `routes/admin.rs` — user listing and patching

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `AdminState` | `#[derive(Debug, Clone)] pub struct` | `store: Store`. | — |
| `AdminState::new` | `pub fn new(store: Store) -> Self` | Constructor. | None. |
| `err` | `pub(crate) fn err(status, code, message) -> Response` | Problem helper (also used by `my_rooms`). | None. |
| `internal_error` | `pub(crate) fn internal_error() -> Response` | 500 helper. | None. |
| `access_response` | `pub(crate) fn access_response(AccessError) -> Response` | 401 `unauthenticated`, 403 `forbidden` (`admin role required`), 500. | None. |
| `require_admin` | `pub(crate) async fn require_admin(store: &Store, session: &Session) -> Result<String, Box<Response>>` | Returns the acting admin's uid or the 401/403/500 response (boxed to keep `Result` small). | Reads the account row. |
| `user_row` | `fn user_row(UserView) -> AdminUserRow` (private) | Maps id, username, site role, disabled, login methods, created at. | None. |
| `update_error_response` | `fn update_error_response(UpdateError) -> Response` (private) | 400 `invalid_site_role`, 404 `user_not_found`, 400 `self_action_forbidden`, 500. | None. |
| `list_users` | `pub async fn list_users(State, session: Session, Query(query): Query<ListQuery>) -> Response` | `200` array of `AdminUserRow`, `limit` default 50 clamped to `ADMIN_LIST_MAX_LIMIT` (200), `offset` default 0, ordered by lowercase username. | Reads all accounts, then identities per row. Errors 401/403/500. |
| `patch_user` | `pub async fn patch_user(State, session: Session, Path(uid): Path<String>, Json(body): Json<PatchUser>) -> Response` | `200` updated `AdminUserRow`. Calls `bakawatch_auth::admin::update_user`. | Writes role/disabled, appends one `audit:admin` entry per applied change, revokes all sessions when disabling. Errors: 400/401/403/404/500. |
| `router` | `pub fn router(state: AdminState) -> Router` | `/admin/users` GET, `/admin/users/{uid}` PATCH. | None. |

## `routes/admin_rooms.rs` — `GET /api/admin/rooms`

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `list_rooms` | `pub async fn list_rooms(State(state): State<AdminState>, session: Session, Query(query): Query<ListQuery>) -> Response` | `200 {"rooms": [AdminRoomRow], "total"}` from `bakawatch_realtime::listing::admin_rooms::list_rooms`, sorted by slug, limit clamped to 200. Index ids without a state are skipped by the engine with a warning. | Reads the SQL registry and room states. Errors 401/403/500. |
| `router` | `pub fn router(state: AdminState) -> Router` | `/admin/rooms` GET. | None. |

`createdAt`/`updatedAt` in the row are the room's `created_at`/`updated_at`
instants (`ownerUpdatedAt` semantics for the former); the handler maps the
engine fields unchanged.

## `routes/oidc_routes.rs` — login and callback

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `oidc_config` | `pub fn oidc_config(cfg: &AuthArgs) -> OidcConfig` | Copies issuer/client id/secret/redirect URL (`unwrap_or_default`) and sets `enabled = cfg.oidc_enabled()`. | None. |
| `failure_status` | `fn failure_status(&OidcFailure) -> StatusCode` (private) | `BadConfig`/`Client` → 500; `Discovery`/`Exchange`/`MissingIdToken` → 502; `InvalidToken` → 401. | None. |
| `OidcState` | `#[derive(Debug, Clone)] pub struct` | `store: Store`, `config: OidcConfig`. | — |
| `OidcState::new` | `pub fn new(store: Store, config: OidcConfig) -> Self` | Constructor. | None. |
| `OidcResponse` | `pub type = Response` | Handler result. | — |
| `err` | `pub(crate) fn err(status, code, message) -> OidcResponse` | Problem helper (shared with `oidc_link`). | None. |
| `oidc_missing` | `pub(crate) fn oidc_missing() -> OidcResponse` | 404 `oidc_disabled`. | None. |
| `failure_response` | `fn failure_response(&OidcFailure, fallback: &str) -> OidcResponse` (private) | Status from `failure_status`, code from `failure.code()`, detail from `failure.detail()` else the fallback. | None. |
| `redirect_response` | `fn redirect_response(Result<String, BeginError>) -> Response` (private) | 302 with `Location`; a URL that is not a valid header value → 502 `oidc_unavailable`; `BeginError::Provider` → `failure_response`; `BeginError::Session` → 500. | None. |
| `begin_authorize` | `pub async fn begin_authorize(config: &OidcConfig, session: &Session) -> Response` | Runs discovery, builds the authorize URL (PKCE S256, fresh `state` + `nonce`), saves the pending login in the session, returns the redirect. Shared by login and link. | One provider discovery round trip; session write. Errors via `redirect_response`. |
| `login` | `pub async fn login(State(state): State<OidcState>, session: Session) -> Response` | 404 when OIDC is disabled, else `begin_authorize`. | Network + session write. |
| `callback_error_response` | `fn callback_error_response(CallbackError) -> OidcResponse` (private) | Maps: `ProviderRefused` 401 `oidc_provider_error`; `MissingParams` 400 `invalid_request`; `NoPendingLogin`/`StateMismatch` 400 `invalid_state`; `Provider` → `failure_response`; `Store`/`Session`/`UsernameExhausted` 500; `AccountDisabled` 403; `SessionChanged` 401; `UnknownAccount` 401; `IdentityConflict` 409 `identity_already_linked`. | None. |
| `callback` | `pub async fn callback(State(state): State<OidcState>, session: Session, Query(query): Query<CallbackQuery>) -> OidcResponse` | 404 when disabled; otherwise `complete_callback` → `200 AuthUser` for `SignedIn` or `Linked`. | Code exchange, ID-token verify, identity link or account find/create, session login; provider network calls. Errors per the mapping. |
| `router` | `pub fn router(state: OidcState) -> Router` | `/auth/oidc/login` GET, `/auth/oidc/callback` GET, `/auth/oidc/link` GET + DELETE. | None. |

## `routes/oidc_link.rs` — link and unlink

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `internal_error` | `fn internal_error() -> OidcResponse` (private) | 500 `internal_error`. | None. |
| `unauthenticated` | `fn unauthenticated() -> OidcResponse` (private) | 401 `unauthenticated`. | None. |
| `unlink_error_response` | `fn unlink_error_response(&UnlinkError) -> OidcResponse` (private) | 404 `unknown_provider`, 401, 404 `identity_not_linked`, 400 `last_login_method`, 500. | None. |
| `link` | `pub async fn link(State(state): State<OidcState>, session: Session) -> Response` | Requires a session; records `link_for_uid` (`begin_link`), then `begin_authorize`. 404 when OIDC is disabled, 401 when no account, 500 on a store/session failure. | Session write; provider network call. |
| `unlink` | `pub async fn unlink(State(state): State<OidcState>, session: Session, Query(query): Query<ProviderSelect>, body: Option<Json<ProviderSelect>>) -> OidcResponse` | Provider from the query, else the JSON body, else `"oidc"`. `200 UnlinkResponse` on success; refuses the last login method. | Deletes the identity row. Errors per the mapping. |

The link flow reuses the login callback: `complete_callback` branches on the
one-time `oidc_link_for` session marker. Sequence diagrams for login, link,
password and session flows are in [`../auth/03-oidc.md`](../auth/03-oidc.md)
and [`../auth/04-session-admin.md`](../auth/04-session-admin.md).
