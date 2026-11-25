# API routes: rooms and playlist

Modules: `routes/rooms/mod.rs`, `rooms/kick.rs`, `rooms/role.rs`,
`rooms/settings.rs`, `rooms/settings_patch.rs`, `routes/playlist/mod.rs`,
`playlist/add.rs`, `playlist/edit.rs`, `playlist/import.rs`,
`routes/playlist_access.rs`.

The handlers are thin HTTP adapters. Authorization, validation, persistence and
fan-out live in `bakawatch-realtime` (room lifecycle, settings, participant
kick/role, playlist REST reducers). Identity comes from the session account, or
from the anonymous `userId`/`userSecret` pair in the body.

| Module | Dependencies |
| --- | --- |
| `rooms/mod.rs` | `axum`, `tower_sessions`, `http_problem`, `bakawatch_auth::caller`, `bakawatch_realtime::{hub::RoomHub, room::lifecycle::delete::request}`, `bakawatch_schema::http::DeleteRequest`, `bakawatch_store` |
| `rooms/kick.rs` | `axum`, `tower_sessions`, `super::RoomsState`, `http_problem`, `bakawatch_auth::caller`, `bakawatch_realtime::{config::RealtimeArgs, room::participant_kick}`, `bakawatch_schema::{http::ParticipantKickRequest, shared::room::snapshot::snapshot_payload}`, `bakawatch_store::slugs` |
| `rooms/role.rs` | as `kick.rs` with `room::participant_role` and `http::ParticipantRoleRequest` |
| `rooms/settings.rs` | `axum`, `tower_sessions`, `super::{RoomsState, settings_patch}`, `http_problem`, `bakawatch_auth::caller`, `bakawatch_realtime::room::settings`, `bakawatch_schema::{http::RoomSettingsPatch, shared::room::snapshot::snapshot_payload}`, `bakawatch_store::slugs` |
| `rooms/settings_patch.rs` | `bakawatch_realtime::room::settings::SettingsPatch`, `bakawatch_schema::http::RoomSettingsPatch` |
| `playlist/mod.rs` | `axum`, `serde_json`, `http_problem`, `bakawatch_realtime::{config::WsConfig, hub::RoomHub, playlist::rest::PlaylistRestError}`, `bakawatch_schema::{http::PlaylistStateResponse, room::RoomState, shared::RoomStateView}`, `bakawatch_store` |
| `playlist/add.rs` | `axum`, `serde_json`, `tower_sessions`, `super`, `playlist_access`, `bakawatch_egress::dns::SystemDns`, `bakawatch_media::resolve::jellyfin::normalize_pasted`, `bakawatch_realtime::{playlist::{cmd::add_resolving, local, preview_jellyfin, rest::mutation}, resolve::live::allowlist, room::state::now_ms}`, `bakawatch_schema::http::{AddLocalRequest, AddUrlRequest}` |
| `playlist/edit.rs` | `axum`, `serde_json`, `tower_sessions`, `super`, `playlist_access`, `bakawatch_realtime::{playlist::{cmd, rest::mutation}, room::state::now_ms}`, `bakawatch_schema::http::{MoveRequest, PlaylistAuthBody, RenameRequest}` |
| `playlist/import.rs` | `axum`, `serde_json`, `tower_sessions`, `super`, `playlist_access`, `bakawatch_realtime::{playlist::{import, rest::{PlaylistRestError, mutation::import_preview}}, room::state::now_ms}`, `bakawatch_schema::http::{ImportRequest, ImportResponse}` |
| `playlist_access.rs` | `tower_sessions`, `bakawatch_auth::caller`, `bakawatch_schema::room::caller::Caller`, `bakawatch_store` |

## `routes/rooms/mod.rs` — room deletion and the rooms router

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `RoomsState` | `#[derive(Debug, Clone)] pub struct` | `store: Store`, `hub: Option<RoomHub>` (live socket handles for fan-out; `None` in tests). | — |
| `RoomsState::new` | `pub fn new(store: Store) -> Self` | State without a hub. | None. |
| `RoomsState::with_hub` | `pub fn with_hub(mut self, hub: RoomHub) -> Self` | Attaches the hub. | None. |
| `err` | `fn err(status, code) -> Response` (private) | Problem body without a detail. | None. |
| `delete_room_handler` | `pub async fn delete_room_handler(State, session: Session, Path(room_id): Path<String>, Json(body): Json<DeleteRequest>) -> Response` | `204` on success. Builds `DeleteAttempt {room_id, confirm, session_actor, anonymous}` and calls `request_delete`. Auth (403) is checked before confirm (400). | Deletes the room, fans `room:deleted` to its sockets, removes the registry entry; admin deletion of someone else's room writes `audit:admin`. Errors: 404 `room_not_found`, 403 `forbidden`, 400 `confirm_mismatch`, 500 `internal_error`. |
| `router` | `pub fn router(state: RoomsState) -> Router` | `/rooms/{id}` DELETE, `/rooms/{id}/settings` PATCH, `/rooms/{id}/participants/{userId}/role` PUT, `/rooms/{id}/participants/{userId}/kick` POST. | None. |

## `rooms/kick.rs` — `POST /api/rooms/{id}/participants/{userId}/kick`

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `err` | `fn err(status, code) -> Response` (private) | Problem helper. | None. |
| `refusal_response` | `fn refusal_response(KickRefusal) -> Response` (private) | `Forbidden`/`Unauthorized` 403; `RoomNotFound`/`TargetNotInRoom` 404; `CannotKickSelf` 400; `Internal` 500. | None. |
| `kick_participant` | `pub async fn kick_participant(State, session: Session, Path((room_id, target_id)): Path<(String, String)>, body: Bytes) -> Response` | Empty body reads as `ParticipantKickRequest::default()`; invalid JSON → 400 `invalid_payload`. Calls `apply_kick`. `200 RoomSnapshotPayload`. | Removes the participant row, logs `participant.kick`, fans `room:kicked` to the target's sockets (they leave the room; they may rejoin at once). `action_log_limit` comes from the hub's serve config, else `RealtimeArgs::default()`. Errors per the mapping. |

## `rooms/role.rs` — `PUT /api/rooms/{id}/participants/{userId}/role`

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `err` | `fn err(status, code) -> Response` (private) | Problem helper. | None. |
| `refusal_response` | `fn refusal_response(RoleRefusal) -> Response` (private) | `InvalidPayload` 400; `Forbidden`/`Unauthorized` 403; `RoomNotFound`/`TargetNotInRoom` 404; `CannotChangeOwner` 400; `Internal` 500. | None. |
| `update_participant_role` | `pub async fn update_participant_role(State, session: Session, Path((room_id, target_id)), body: Bytes) -> Response` | Parses `ParticipantRoleRequest` (`role` = `moderator` or `guest`; `owner` rejected), calls `set_role`. Owner only. `200 RoomSnapshotPayload`. | Persists the new role on the participant entry, fans `room:snapshot` and `room:admission:changed`. Body parse failure → 400 `invalid_payload`. |

## `rooms/settings.rs` — `PATCH /api/rooms/{id}/settings`

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `err` | `fn err(status, code) -> Response` (private) | Problem helper. | None. |
| `refusal_response` | `fn refusal_response(SettingsRefusal) -> Response` (private) | `InvalidPayload`/`SlugInvalid` 400; `Unauthorized`/`Forbidden` 403; `RoomNotFound` 404; `SlugTaken` 409; `Internal` 500. | None. |
| `patch_room_settings` | `pub async fn patch_room_settings(State, session: Session, Path(room_id): Path<String>, body: Bytes) -> Response` | Whitespace-only body reads as `{}`; other non-object JSON → 400. Maps the wire body with `into_settings_patch` into `SettingsAttempt` and calls `patch_settings`. `200 RoomSnapshotPayload` (the new `roomId` after a rename, `admissionVersion` in `roomSecurity`). | All fields validate before anything persists. Non-slug changes land in one `SET`; a slug change persists the mutated record, then moves the SQL registry row and the Valkey record (rolling both back when the move refuses). Fans `room:snapshot` + `room:admission:changed`. Owner-only fields: password, default role, slug; display name also moderators; YouTube IFrame also site admins; slug requires a signed-in owner. |

## `rooms/settings_patch.rs`

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `into_settings_patch` | `pub fn into_settings_patch(patch: &RoomSettingsPatch) -> SettingsPatch` | Copies `join_password`, `default_role`, `youtube_iframe`, `display_name`, `slug`, `sponsor_block` into the realtime patch type. | None; no validation here. |

## `routes/playlist/mod.rs` — playlist REST state and errors

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `PlaylistState` | `#[derive(Debug, Clone)] pub struct` | `store: Store`, `ws_config: WsConfig` (limits and snapshot flags), `hub: Option<RoomHub>`. | — |
| `PlaylistState::new` | `pub fn new(store: Store, ws_config: WsConfig) -> Self` | State without a hub. | None. |
| `PlaylistState::with_hub` | `pub fn with_hub(mut self, hub: RoomHub) -> Self` | Attaches the hub. | None. |
| `err` | `fn err(status, code, detail: Option<&str>) -> Response` (private) | Problem helper. | None. |
| `error_response` | `pub fn error_response(PlaylistRestError) -> Response` | `InvalidPayload` 400; `RoomNotFound`/`ItemNotFound`/`PreviewNotFound` 404; `PlaylistLimit` 409 `playlist_limit`; `PreviewRequired` 409 `playlist_preview_required`; `Ssrf(reason)` 400 `ssrf_blocked`; `Unauthorized(detail)` 403 `unauthorized`; `Internal` 500. | None. Takes the error by value because `Result<_, Response>` would trip `result_large_err`. |
| `decode_body` | `pub fn decode_body<T: DeserializeOwned>(body: Option<Json<Value>>) -> Result<T, PlaylistRestError>` | Decodes a JSON body into a DTO; missing body or shape violation → `InvalidPayload`. | None. |
| `playlist_response` | `fn playlist_response(state: &RoomState) -> PlaylistStateResponse` (private) | Success body: `{roomId, state: RoomStateView}`. | None. |
| `router` | `pub fn router(state: PlaylistState) -> Router` | Six routes (see the route table in `06-routes.md`). | None. |

Submodules `add`, `edit`, `import` are private (`mod add;`); their handlers are
only reachable through `router`.

## `playlist/add.rs`

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `add_url_handler` | `pub async fn add_url_handler(State, session: Session, Path(room_id): Path<String>, body: Option<Json<Value>>) -> Response` | Decodes `AddUrlRequest`, normalizes a pasted Jellyfin link (`normalize_pasted`), refuses Jellyfin series/season links with `PreviewRequired`, then runs `mutate` with `add_resolving` (SSRF gate via `allowlist(&engine)` + `SystemDns`). `201 PlaylistItem` with the resolver follow-up already applied. | SSRF validation, DNS lookup, resolver run before the response, persists room state, fans `room:snapshot` when a hub is attached. |
| `add_local_handler` | `pub async fn add_local_handler(State, session: Session, Path(room_id): Path<String>, body: Option<Json<Value>>) -> Response` | Decodes `AddLocalRequest`, `parse_add_local` + `add_local` inside `mutate`. `201 PlaylistItem`, item stays `resolving` until the provider publishes `local-media:ready`. | Persists room state, fan-out. Errors: 400 `invalid_payload`, 403, 404, 409 `playlist_limit`, 500. |

Both build `RestMutation { hub, serve, session_actor }` and `RestIdentity` from
the anonymous pair in the body.

## `playlist/edit.rs`

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `rename_handler` | `pub async fn rename_handler(State, session, Path((room_id, item_id)): Path<(String, String)>, body: Option<Json<Value>>) -> Response` | `playlist::cmd::rename`; blank names rejected by the reducer. `200 PlaylistStateResponse`. | Persists, fan-out. Errors 400/403/404/500. |
| `remove_handler` | `pub async fn remove_handler(...) -> Response` | `playlist::cmd::remove`; removing the head hands playback to the next item. `200`. | Persists, fan-out. |
| `retry_handler` | `pub async fn retry_handler(...) -> Response` | `retry_reset` then a `FollowUp {item_id, url, name}` from the stored item, so the resolver runs again. `200`. | Persists, resolver follow-up, fan-out. |
| `move_handler` | `pub async fn move_handler(...) -> Response` | Finds the item index, converts `to_index` (`usize::try_from`, failure → `BadPayload`), calls `reorder`. `200`. | Persists, fan-out. |

## `playlist/import.rs`

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `import_handler` | `pub async fn import_handler(State, session, Path(room_id): Path<String>, body: Option<Json<Value>>) -> Response` | Validates through the socket's parser (`parse_import_payload_value`, envelope `type` filled in) and calls `import_preview`. `200 ImportResponse {outcome}`. | Adds the preview entries, persists, fans `room:snapshot`. Unknown ids are skipped; duplicates and a full playlist spill to `skipped`; unavailable/rejected entries land in `failed`. Errors: 400/403/404/500. |

## `routes/playlist_access.rs`

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `session_actor` | `pub async fn session_actor(store: &Store, session: &Session) -> Result<Option<Caller>, ()>` | The session's account as a schema `Caller`: `Ok(None)` anonymous, `Err(())` when the store fails. The authorization decision itself is in `bakawatch_realtime::playlist::rest`. | Reads the account. |
