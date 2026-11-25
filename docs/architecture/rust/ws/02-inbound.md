# WS inbound dispatch and handlers

Modules: `crates/ws/src/inbound/mod.rs`, `join.rs`, `local_media.rs`,
`playback.rs`, `playlist.rs`, `presence_media.rs`, `cursor_point.rs`.

| Module | Dependencies |
| --- | --- |
| `inbound/mod.rs` | `std::{collections::HashSet, time::Instant}`, `axum` (extractor, ws), `serde_json`, `tokio::sync::mpsc`, `bakawatch_ratelimit::room::RoomUser`, `bakawatch_realtime::{dispatch::{join::SessionKind, router}, hub::rooms::SocketId}`, `bakawatch_schema::{room::{Role, caller::Caller}, shared, ws}`, `bakawatch_telemetry`, `crate::WsState` |
| `inbound/join.rs` | `serde_json`, `tokio::sync::mpsc`, `bakawatch_realtime::{dispatch::{join, parse_join_payload, resolve_caller, router, s2c}, room::{gate, lifecycle::delete, state::now_ms}}`, `bakawatch_schema::{room::{Role, caller::Caller}, shared}`, `bakawatch_telemetry::redact`, `super::{SocketState, send_values}`, `crate::WsState` |
| `inbound/local_media.rs` | `tokio::sync::mpsc`, `bakawatch_realtime::{dispatch::router, hub::{abr, local_media}, room::gate}`, `bakawatch_schema::ws`, `super::{SocketState, send_values}`, `crate::WsState` |
| `inbound/playback.rs` | `tokio::sync::mpsc`, `bakawatch_realtime::{dispatch::{router, snapshot}, room::{playback, state::now_ms, store::RoomStateUpdateError}}`, `bakawatch_schema::{room::RoomState, shared::{FanoutEvent, PlaybackOp}, ws::{ClientMessage, client::playback_command_from_message}}`, `crate::WsState` |
| `inbound/playlist.rs` | `tokio::sync::mpsc`, `bakawatch_realtime::{dispatch::router, room::{gate, state::now_ms}}`, `bakawatch_schema::{shared::PlaylistCommand, ws}`, `super::{SocketState, send_values}`, `crate::WsState` |
| `inbound/presence_media.rs` | `tokio::sync::mpsc`, `bakawatch_realtime::{dispatch::{presence_batch_event, router, s2c::presence_entries}, room::{playback::control_event, presence, state::now_ms, store::RoomStateUpdateError}}`, `bakawatch_schema::shared`, `super::{SocketState, send_values}`, `crate::WsState` |
| `inbound/cursor_point.rs` | as `presence_media.rs` with `apply_cursor_point` and `CursorPointMessage` |

The inbound wire envelope is flat: `{type, requestId?, sourceUserId?, ...fields
inline}`. A text frame parses once into the typed `ClientMessage` union at the
transport; dispatch matches on the enum. Anything a handler answers is queued on
the sender's socket only; room-wide effects are published through the fan-out.

## `inbound/mod.rs` — dispatch

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `MaybeSession` | `pub struct MaybeSession(pub Option<tower_sessions::Session>)` | Extractor for the optional session (axum 0.8's `Option<T>` needs `OptionalFromRequestParts`, which `Session` lacks). Without the session layer the socket joins anonymously. | — |
| `impl FromRequestParts<S> for MaybeSession` | `async fn from_request_parts(parts, _state) -> Result<Self, Infallible>` | Clones the `Session` request extension. | Infallible. |
| `SocketState` | `pub struct` | `id: SocketId`, `rooms: HashSet<String>` (fan-out filter), `user_id: Option<String>` (rate-limit identity), `session_kind: SessionKind`, `role: Role`, `caller: Option<Caller>`. Unjoined sockets stay `room`/`guest`, which denies every mutation. | — |
| `SocketState::new` | `pub fn new(id: SocketId) -> Self` | Fresh unjoined state. | None. |
| `room_for_message` | `pub(crate) fn room_for_message(sock, msg: &ClientMessage) -> Option<String>` | The envelope's `roomId` when present, else the socket's first joined room. | None. |
| `send_values` | `async fn send_values(out_tx, events: &[Value]) -> bool` (private) | Queues each event as a text frame; records `ws_nack` for `room:error` payload codes; returns `false` on the first queue overflow. | Queue writes + telemetry. |
| `reply_code` | `pub fn reply_code(events: &[Value]) -> String` | The `room:error` code of the first direct reply (decoded through `RoomErrorMessage`), else `"reply"`. | None. |
| `RouteRun` | `struct { ok: bool, outcome: String }` (private) | Queue-survival flag plus the span outcome label. | — |
| `RouteReply` | `enum { Completed(RouteRun), InvalidPayload }` (private) | A route's answer. | — |
| `run_route` | `async fn run_route(state, out_tx, sock, session, msg, route: RouteOutcome) -> RouteReply` (private) | Matches the router outcome: `Reply(events)` queues the events with the reply code; `Join` → `handle_join`; `Playback` → `handle_playback`; `Playlist` → `handle_playlist`; `PlaylistPreview`; `Signal`; `ParticipantUpdate`; `SeekPreview`; `CursorPoint`; `ViewerPreferences`. A variant/message mismatch → `InvalidPayload`. | Runs the handler; queues frames. |
| `dispatch_direct` | `async fn dispatch_direct(state, out_tx, sock, msg) -> Option<bool>` (private) | Messages with no router entry: `room:delete` → `handle_room_delete`, `local-media:chunk` → `handle_local_chunk`, `local-media:ready`, `local-media:abr:publish`, `viewer:remint`. `None` when the router owns the message. | Runs the handler. |
| `join_user_id` | `fn join_user_id(msg) -> Option<String>` (private) | The `userId` from a `room:join` payload (identity before the socket has joined). | None. |
| `rate_limit_user` | `fn rate_limit_user(sock, msg) -> Option<String>` (private) | Joined account first, else the envelope's `sourceUserId`, else the join payload's `userId`; blank is ignored. | None. |
| `dispatch_inbound_envelope` | `pub async fn dispatch_inbound_envelope(state: &WsState, out_tx, sock: &mut SocketState, session: &Option<Session>, msg: ClientMessage) -> bool` | Tries `dispatch_direct`; otherwise builds the `(room, user)` rate-limit key, records the room on the current span, obtains a `RouteOutcome` from `state.router().route(msg_type, rate_limit_kind, key, session_kind, role)`, runs it, records `ws_outcome` and logs one debug line. Returns `false` only when the outbound queue overflowed. | Rate-limit bucket consumption, handler effects, telemetry. |
| `route_key` | `fn route_key(room: Option<&str>, user: Option<&str>) -> Option<RoomUser>` (private) | Key only when both are known. | None. |
| `log_dispatch` | `fn log_dispatch(msg_type, outcome, started, room, user)` (private) | Debug line with the elapsed ms and redacted room/user ids. | Log line. |

Dispatch order: direct handlers first, then the router, whose gate and buckets
run before the handler. A queue overflow anywhere ends the socket with `1013`.

## `inbound/join.rs` — `room:join` and `room:delete`

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `handle_room_delete` | `pub(crate) async fn handle_room_delete(state, out_tx, sock, msg: &RoomDeleteMessage) -> bool` | Targets the envelope slug or the first joined room; gate `room:delete`; `authorize_delete` (room exists, `confirm` matches, caller proven at join); then `delete_and_announce`. Nacks `invalid_payload`, `unauthorized`, `room_not_found`, `confirm_mismatch`, `internal`. | Deletes the room, fans `room:deleted`, removes the registry entry, logs `room deleted`. |
| `delete_and_announce` | `async fn delete_and_announce(state, room, actor: &Caller) -> Result<(), &'static str>` (private) | `delete_room` (which also writes the admin audit entry when applicable), publishes `room:deleted`, removes the registry room. | Store delete + fan-out + registry write. |
| `delete_target_room` | `fn delete_target_room(sock, msg) -> Option<String>` (private) | Envelope slug, else first joined room. | None. |
| `authorize_delete` | `async fn authorize_delete(state, sock, room, confirm) -> Result<Caller, &'static str>` (private) | Loads the live state, checks `confirm_matches`, returns `sock.caller` (proven at join). | One store read. |
| `JoinReply` | `struct { room_id: Option<String>, control: Option<Value>, direct: Vec<Value> }` (private) | Split of the backend's join events. | — |
| `split_join_events` | `fn split_join_events(events: &[Value]) -> JoinReply` (private) | `room:snapshot` (carries the room id) and other direct events are queued for the sender; `room:control` is held for fan-out. Classification is by decoding the typed S2C structs. | None. |
| `handle_join` | `pub(crate) async fn handle_join(state, out_tx, sock, session: Option<&Session>, msg: &RoomJoinMessage) -> bool` | Resolves the account and fills the display name, validates display fields (`invalid_payload` when overlong), calls `backend().handle_join(payload, account, serve_config, now_ms)`, splits the reply, attaches a viewer token, queues the direct events; on a rejected join logs the reason and returns; else records the identity and announces. | Session→account read, backend join (persists the participant), registry join, ticker start, registry store, `room:control` fan-out. |
| `JoinRequest` | `struct { account: Option<Caller>, msg: RoomJoinMessage }` (private) | Prepared join input. | — |
| `prepare_join` | `async fn prepare_join(state, session, msg) -> JoinRequest` (private) | Asks `state.account_session(session)`; an explicit `username` wins, otherwise the account's presence name is filled in (anonymous petnames untouched). | Account read. |
| `announce_join` | `async fn announce_join(state, sock, room, control)` (private) | Inserts the room into `sock.rooms`, registers the socket (`registry().join`), logs `room join`, ensures the room ticker, publishes `room:control`. | Registry write, ticker task, fan-out. |
| `fill_account_name` | `fn fill_account_name(msg: &mut RoomJoinMessage, presence_name: Option<&str>)` (private) | Sets `username` when absent and the presence name is non-blank. | None. |
| `attach_viewer_token` | `async fn attach_viewer_token(state, account, msg, reply)` (private) | L01: mints the viewer capability for the joining identity (account uid, else the join payload's `userId`) and attaches it to the direct `session:capabilities`. | Store write of the capability. |
| `log_join_rejection` | `fn log_join_rejection(direct: &[Value])` (private) | Debug line with the rejection reason from `room:join:rejected`. | Log line. |
| `joined_role` | `fn joined_role(direct: &[Value]) -> Role` (private) | Role from the direct `session:capabilities`, default `Guest`. | None. |
| `record_join_identity` | `fn record_join_identity(sock, msg, account, direct, payload)` (private) | Stores the joined surface, the room role, the rate-limit identity (account uid, else `userId`), and the proven caller (`parse_join_payload` + `resolve_caller`). | Mutates `SocketState`. |

## `room:join` sequence

```mermaid
sequenceDiagram
    participant C as client
    participant T as "transport::text_frame"
    participant D as "dispatch_inbound_envelope"
    participant J as "inbound::join"
    participant A as "auth AccountResolver"
    participant B as "realtime backend"
    participant R as "RoomRegistry"
    participant F as "fanout"
    C->>T: {type:"room:join", roomId, userId?, sessionKind}
    T->>T: parse ClientMessage, dedupe requestId, ws.inbound span
    T->>D: dispatch_inbound_envelope
    D->>D: router.route (gate + WS bucket)
    D->>J: handle_join
    J->>A: account_session(session)
    A-->>J: caller + presence name (or none)
    J->>B: handle_join(payload, account, serve_config, now)
    B-->>J: room:snapshot + session:capabilities + room:control
    J->>J: split events, attach viewer token
    J->>C: direct events (snapshot, capabilities)
    alt join rejected
        J-->>C: room:join:rejected (logged reason)
    else joined
        J->>R: join(room, socket id, user id)
        J->>F: publish room:control
        J->>J: record session_kind, role, user_id, caller
        J->>J: ticker::ensure_started(room)
    end
```

## `inbound/local_media.rs` — local-file relay messages

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `handle_local_chunk` | `pub(crate) async fn handle_local_chunk(state, out_tx, sock, msg: &LocalMediaChunkMessage) -> bool` | Gate `local-media:chunk` (`unauthorized` when refused); hands the provider's JSON answer to the parked `local-media:read` request; late/unknown `requestId`s are dropped silently. | Wakes a parked read; queues its events. |
| `handle_binary_chunk` | `pub(crate) async fn handle_binary_chunk(state, out_tx, sock, frame: &[u8]) -> bool` | Same gate; `accept_chunk_frame` for the binary fast path (G03). Malformed frames are dropped without a reply. | Wakes a parked read. |
| `handle_local_ready` | `pub(crate) async fn handle_local_ready(state, out_tx, sock, msg: &LocalMediaReadyMessage) -> bool` | Gate `local-media:ready`; blank id → `invalid_payload`; needs room + owner; `ready == Some(false)` unmarks the socket and invalidates viewers at zero presence; else `mark_ready` publishes relay meta, records the provider socket and tracks owners. | Store writes, provider registry, fan-out events. |
| `handle_abr_publish` | `pub(crate) async fn handle_abr_publish(state, out_tx, sock, msg: &AbrPublishMessage) -> bool` | Gate `local-media:abr:publish`; needs room + owner; `abr::publish` validates 1..=8 renditions and ownership, stores the record, replies with `local-media:ready` for the parent. | Store writes, fan-out, direct reply. |
| `handle_viewer_remint` | `pub(crate) async fn handle_viewer_remint(state, out_tx, sock, msg: &ViewerRemintMessage) -> bool` | Rotates the range-route capability for the sender and answers `session:capabilities` + `viewerToken`. No gate call (the send is read-only for the caller). | Store write. |
| `room_and_owner` | `fn room_and_owner(sock, slug: Option<String>) -> Option<(String, String)>` (private) | Envelope room (else first joined room) plus `sock.user_id`. | None. |

## `inbound/playback.rs` — playback commands

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `command_room` | `fn command_room(sock, msg) -> Option<String>` (private) | Envelope slug, else first joined room. | None. |
| `UpdatedRoom` | `struct { state: RoomState, changed: bool }` (private) | Result of one update. | — |
| `apply_update` | `async fn apply_update(state, room, msg, op: PlaybackOp, actor, now, limit) -> Result<UpdatedRoom, &'static str>` (private) | Runs the backend CAS (`backend().update_room`) with the pure `playback::apply_command`; a command-build failure → `invalid_payload`. | Store read-modify-write. |
| `update_error_code` | `fn update_error_code(&RoomStateUpdateError<E>) -> &'static str` (private) | `Mutate` → `invalid_payload`; `NotFound` → `room_not_found`; anything else → `internal`. | None. |
| `handle_playback` | `pub(crate) async fn handle_playback(state, out_tx, sock, msg, op: PlaybackOp) -> bool` | Applies one play/pause/seek/rate command. No-op commands answer only the sender with the current `room:control`; real changes fan out `room:control` + `room:snapshot` (with the action log). | Store write, fan-out. Errors: `invalid_payload`, `room_not_found`, `internal`. |
| `log_playback` | `fn log_playback(op, room, revision)` (private) | Debug line with the redacted room and revision. | Log line. |

## `inbound/playlist.rs` — playlist commands and preview

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `handle_playlist` | `pub(crate) async fn handle_playlist(state, out_tx, sock, msg) -> bool` | Resolves the room, builds the command (`playlist_command_from_message`; failure → `BadPayload` event), applies the reason gate for `playlist:advance` (`authorize_advance`: `skip` needs the mutation permission, `ended` passes the coarse gate), computes `can_mutate`, then `hub::playlist::run_playlist_command`. Sends direct replies only; snapshots fan out. Empty actor → `invalid_payload`. | Store writes, resolver follow-ups, fan-out. |
| `handle_playlist_preview` | `pub(crate) async fn handle_playlist_preview(state, out_tx, sock, msg: &PlaylistPreviewMessage) -> bool` | Needs a room; runs `hub::preview::run_preview` (SSRF-gated flat enumeration, capped at `PLAYLIST_IMPORT_MAX_ITEMS`, stored under `playlist:preview:{previewId}` with TTL 900 s bound to the room and caller) and answers `playlist:preview:result` on the sender's socket. | Resolve/probe network calls, store write with TTL, direct reply. |

## `inbound/presence_media.rs` — presence, seek preview, viewer preferences

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `resolve_room` | `fn resolve_room(sock, room: Option<String>) -> Option<String>` (private) | Envelope room, else first joined room. | None. |
| `actor` | `fn actor(sock) -> String` (private) | `sock.user_id` or empty. | None. |
| `nack` | `async fn nack(out_tx, code: &str) -> bool` (private) | Queues one `room:error`. | Queue write. |
| `handle_participant_update` | `pub(crate) async fn handle_participant_update(state, out_tx, sock, msg: &ParticipantUpdateMessage) -> bool` | Applies the sender's presence patch (`apply_participant_update`) under the CAS loop, then fans out `presence:batch` with the room's per-user clocks. | Store write, fan-out. Errors: `invalid_payload`, `room_not_found`, `internal`. |
| `handle_seek_preview` | `pub(crate) async fn handle_seek_preview(state, out_tx, sock, msg: &SeekPreviewMessage) -> bool` | Sets/clears `playback.seekPreview` (`apply_seek_preview`) and fans out `room:control`; the anchor never moves. | Store write, fan-out. |
| `handle_viewer_preferences` | `pub(crate) async fn handle_viewer_preferences(state, out_tx, sock, msg: &ViewerMediaPreferencesMessage) -> bool` | Stores the sender's per-item choice (`apply_viewer_preferences`). Answers nothing and fans out nothing: the choice is private and rides the next `room:snapshot`. | Store write. |

## `inbound/cursor_point.rs` — shared pointer

| Item | Signature | Purpose | Side effects / errors |
| --- | --- | --- | --- |
| `resolve_room` | `fn resolve_room(sock, room) -> Option<String>` (private) | As above. | None. |
| `nack` | `async fn nack(out_tx, code) -> bool` (private) | One `room:error`. | Queue write. |
| `handle_cursor_point` | `pub(crate) async fn handle_cursor_point(state, out_tx, sock, msg: &CursorPointMessage) -> bool` | Sets or clears the sender's labelled pointer (`apply_cursor_point`), persists, fans out `room:control`; never seeks and never bumps the revision. | Store write, fan-out. Errors: `invalid_payload`, `room_not_found`, `internal`. |

The router already ran the per-message WS buckets for all of these; handlers
only validate, resolve the room, persist and answer.
