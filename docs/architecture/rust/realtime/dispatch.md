# dispatch — join flow, router, S2C constructors, snapshot

Files:

| File | Lines |
| --- | --- |
| `crates/realtime/src/dispatch/mod.rs` | 75 |
| `crates/realtime/src/dispatch/join.rs` | 175 |
| `crates/realtime/src/dispatch/join_core.rs` | 84 |
| `crates/realtime/src/dispatch/store_join.rs` | 237 |
| `crates/realtime/src/dispatch/router/mod.rs` | 196 |
| `crates/realtime/src/dispatch/router/checks.rs` | 37 |
| `crates/realtime/src/dispatch/s2c.rs` | 130 |
| `crates/realtime/src/dispatch/snapshot.rs` | 44 |

Purpose: `room:join` validation and its S2C events, the store-backed join flow,
the message-type router (rate bucket + role gate), and the remaining S2C
envelope constructors. Callers publish returned values through the hub fan-out.

Depends on: `bakawatch_schema::{room, shared, ws::MessageKind}`,
`bakawatch_ratelimit::room::{RoomLimits, RoomUser}`, `bakawatch_store`,
`crate::config`, `crate::identity`, `crate::room` (gate, lifecycle, state,
security), `crate::hub`.

Note: `join.rs`, `join_core.rs` and `store_join.rs` refer to a `super::flow`
module ("the in-memory join in [`flow`]", `handle_join_fake`). No
`dispatch/flow` module exists in this crate; the references are stale. Unclear
what the in-memory join shell is today.

---

## dispatch/mod.rs

| Item | Signature | Behaviour |
| --- | --- | --- |
| `PRESENCE_BATCH_INTERVAL_MS` | `pub const i64 = 250` | Cadence (~250 ms clocks). |
| `should_emit_presence_batch` | `fn should_emit_presence_batch(now_ms: i64, last_emit_ms: Option<i64>) -> bool` | `None` always emits; otherwise `now - last >= 250`. A backwards clock emits nothing until time catches up. |
| `presence_batch_event` | `fn presence_batch_event(room_id: &str, entries: Vec<PresenceEntry>) -> ServerMessage` | `presence:batch` envelope. |
| Re-exports | `join::{JoinPayload, JoinReject, SessionKind, capabilities_event, control_event, parse_join_payload, rejected_event, resolve_caller}`, `router::{HandlerId, INVALID_PAYLOAD_CODE, RATE_LIMITED_CODE, RouteOutcome, Router, error_event}`, `snapshot::build_snapshot_message` | Public surface for the transport and the API. |

The module doc lists S2C events "not yet emitted on a timer" (structure ticks,
local-media relay, preview/import results, `room:deleted` emission). That list
is stale: the ticker emits structure/control, preview results are emitted by
`hub::preview`, and deletion publishes `room:deleted` from
`hub`/`delete/request`.

---

## dispatch/join.rs

| Item | Shape / signature | Behaviour |
| --- | --- | --- |
| `JoinPayload` | `struct { room_id: Option<String>, user_id: Option<String>, user_secret: Option<String>, join_password: Option<String>, username: Option<String>, session_kind: SessionKind }`, `Deserialize`, camelCase, `Default` | Validated payload. Unknown fields (including `controlToken`) are ignored. `room_id` is required in practice: absent/blank is refused as `room_not_found` (a join never creates). |
| `JOIN_USERNAME_MAX_CHARS` | `pub const usize = 64` | Display-name length bound. |
| `join_display_fields_valid` | `fn join_display_fields_valid(username: Option<&str>) -> bool` | Length bound only; absent or non-string fields are serde's concern. |
| `parse_join_payload` | `fn parse_join_payload(payload: &Value) -> Result<JoinPayload, String>` | `serde_json::from_value`; the error is the serde message. |
| `JoinReject` | `enum { PasswordRequired, InvalidPassword, RoomNotFound, InvalidPayload, RateLimited, IdentityMismatch }` | `reason()` → snake_case wire codes (`password_required`, `invalid_password`, `room_not_found`, `invalid_payload`, `rate_limited`, `identity_mismatch`). Creation refusals are not join reasons (they are `RejectReason` on `POST /api/rooms`). |
| `resolve_caller` | `fn resolve_caller(payload: &JoinPayload, account: Option<Caller>) -> Result<Caller, JoinReject>` | A pre-authenticated account caller wins (the WS layer supplies it); otherwise `admission::anonymous_caller(userId, userSecret)`; otherwise `IdentityMismatch` (never a silent anonymous join). |
| `check_password` | `pub(crate) fn check_password(state: &RoomState, given: Option<&str>) -> Result<(), JoinReject>` | No password set → `Ok`. Otherwise a non-empty candidate is required (`PasswordRequired`) and verified with the sync argon2 path (`InvalidPassword`). |
| `rejected_event` | `fn rejected_event(reason: JoinReject, room_id: Option<&str>) -> ServerMessage` | `room:join:rejected`. |
| `capabilities_event` | `fn capabilities_event(room_id, user_id, role: Role) -> ServerMessage` | `session:capabilities` without a viewer token. |
| `control_event` | `fn control_event(state: &RoomState) -> ServerMessage` | `room:control` structure payload. |
| `SessionKind` | re-export from schema | `room`, `player`, `control`, `embed`. |

---

## dispatch/join_core.rs

Pure join decisions shared by both backends: no store, no network, no argon2.
The shells do identity and persistence, then call these.

| Item | Signature | Behaviour |
| --- | --- | --- |
| `join_username` | `fn join_username(state: &RoomState, caller: &Caller, requested: Option<&str>) -> Option<String>` | Explicit username wins. An anonymous caller with none keeps the name it already has in this room, else gets a random petname slug. Accounts without a username get `None`. |
| `apply_join` | `fn apply_join(state: &mut RoomState, caller: &Caller, payload: &JoinPayload, now_ms: i64) -> Result<Role, JoinReject>` | Password gate first (`Err` leaves the state untouched). Role: owner by id match, else `default_join_role`. Builds a participant (`Participant::new(role, now)`, username above) and `add_participant` (clears `empty_since`). Returns the role. |
| `join_events` | `fn join_events(state, room_id, caller, role, youtube_iframe_default) -> Vec<ServerMessage>` | The three success events: snapshot, capabilities, control. |

---

## dispatch/store_join.rs — store-backed join

Join only. Creation is `POST /api/rooms`
([`admission::create_room`](../../../../crates/realtime/src/room/lifecycle/admission/create.rs)).

| Item | Shape / signature | Behaviour |
| --- | --- | --- |
| `internal_error` (private) | `fn -> ServerMessage` | `room:error` `internal`. |
| `join_existing_room` (private) | `async fn -> Result<Option<Vec<ServerMessage>>, ()>` | `get_state`: present → `join_room`; absent → `Ok(None)`; error → `Err(())`. |
| `join_attempt_allowed` (private) | `fn(&RoomLimits, room, user) -> bool` | Spends one `room:join` cell for `(room, user)` before any verify. |
| `handle_join_live` | `async fn handle_join_live(store, payload: &Value, account: Option<Caller>, limits: &RoomLimits, config: &WsConfig, now_ms) -> Vec<ServerMessage>` | Parse (failure → `rejected_event(InvalidPayload, None)`); trim `roomId`; resolve the caller (`IdentityMismatch`); blank `roomId` → `RoomNotFound` with no room id; a named attempt over the `room:join` bucket → `RateLimited`; a live room → `join_room`; a missing room → `RoomNotFound` with the room id, nothing written; store error → `internal`. Returns exactly one failure event or snapshot + capabilities + control. |
| `join_room` (private) | `async fn -> Vec<ServerMessage>` | Anonymous identity: read the hash; `Some` → verify (`Ok(false)` → `IdentityMismatch`; task error → `internal`); `None` → `store_identity` (failure → `internal`). Then CAS `room_state_update` with `join_core::apply_join`; `Mutate(reason)` → the rejection event; any other error → `internal` (a room deleted or raced between the existence check and the update fails closed). Then `join_events`. |

```mermaid
flowchart TD
  A[parse payload] -->|bad| R1[join rejected invalid_payload]
  A --> B[resolve caller]
  B -->|no identity| R2[join rejected identity_mismatch]
  B --> C{roomId given?}
  C -->|no| R5[join rejected room_not_found]
  C -->|yes| RL{room:join bucket}
  RL -->|spent| R6[join rejected rate_limited]
  RL -->|ok| D{room live?}
  D -->|no| R5b[join rejected room_not_found, nothing written]
  D -->|store error| E[room error internal]
  D -->|yes| JOIN[join_room]
  JOIN --> F{anonymous?}
  F -->|yes| G{identity hash stored?}
  G -->|yes| H{verify}
  H -->|mismatch| R3[join rejected identity_mismatch]
  H -->|match| I[CAS apply_join]
  G -->|no| J[store_identity]
  J --> I
  I -->|gate rejection| R4[join rejected password reason]
  I -->|other error| E
  I --> K[snapshot + capabilities + control]
```

Identity verification is awaited before the CAS. The password gate is checked
before the CAS too: `check_password` awaits the off-thread argon2id verify
(`identity::argon::verify_join_password_async`) against the record loaded just
before. The CAS closure (`join_core::apply_join`) is pure: it applies that
verdict only while the stored `join_password_hash` still matches the one
verified, and otherwise refuses with `invalid_password`.

---

## dispatch/router — message routing

`HandlerId` (`Clone, Copy, Debug, PartialEq, Eq, Hash`):

| Variant | Wire types |
| --- | --- |
| `Join` | `room:join` |
| `Playback(PlaybackOp)` | `playback:play`, `playback:pause`, `playback:seek`, `playback:rate`, `sponsorblock:cancel`, `sponsorblock:undo` |
| `Playlist` | `playlist:select`, `playlist:advance`, `playlist:item:error`, `playlist:item:duration`, `playlist:item:title` |
| `PlaylistPreview` | `playlist:preview` |
| `Signal` | `local-media:webrtc:signal` |
| `ParticipantUpdate` | `participant:update` |
| `SeekPreview` | `seek:preview` |
| `CursorPoint` | `cursor:point` |
| `ViewerPreferences` | `viewer:media:preferences` |

`HandlerId::for_message_type(&str) -> Option<Self>`; unknown types (`room:delete`
and local-media provider messages are intercepted by the transport) → `None`.

`RouteOutcome` (`Clone, Debug, PartialEq`): `Join`, `Playback(PlaybackOp)`,
`Playlist`, `PlaylistPreview`, `Signal`, `ParticipantUpdate`, `SeekPreview`,
`CursorPoint`, `ViewerPreferences`, `Reply(Vec<ServerMessage>)`.

`Router` — `struct { limits: RoomLimits }`, `Debug`. Owns the WS buckets
(per `(room, user)` spend).

| Item | Signature | Behaviour |
| --- | --- | --- |
| `Router::new` | `fn new() -> Self` | Empty buckets. |
| `Router::route` | `fn route(&self, msg_type: &str, rate_limit_kind: Option<MessageKind>, key: Option<&RoomUser>, session_kind: SessionKind, role: Role) -> RouteOutcome` | 1) With both a bucket kind and a key, `limits.check(kind, key)`; denied → `Reply([room:error rate_limited])` with `retry_after_ms` clamped to `u64` and a `debug!` (bucket + backoff only, never the key). 2) `gate::authorize`; denied → `Reply([room:error unauthorized])`. 3) Map `HandlerId` to `RouteOutcome`; `None` → `Reply([room:error invalid_payload])`. `room:join` is never gated. |
| `Default` | | `new()`. |

`router/checks.rs`:

| Item | Signature | Behaviour |
| --- | --- | --- |
| `INVALID_PAYLOAD_CODE` | `pub const &str = "invalid_payload"` | |
| `RATE_LIMITED_CODE` | `pub const &str = "rate_limited"` | |
| `error_event` | `fn error_event(code: &str, retry_after_ms: Option<u64>) -> ServerMessage` | `room:error` with optional backoff. |
| `error_event_with_reason` | `fn error_event_with_reason(code: &str, reason: &str) -> ServerMessage` | Same message with a failure reason (resolver/preview failures). |

---

## dispatch/s2c.rs — remaining S2C constructors

| Item | Signature | Behaviour |
| --- | --- | --- |
| `admission_changed_event` | `fn admission_changed_event(&RoomState) -> ServerMessage` | `room:admission:changed`; the public admission view only (no hash/salt). |
| `capabilities_event_full` | `fn capabilities_event_full(room_id, user_id, role: Role, viewer_token: Option<&str>) -> ServerMessage` | `session:capabilities` with an optional `viewerToken`. |
| `room_deleted_event` | `fn room_deleted_event(room_id: &str) -> ServerMessage` | `room:deleted`; the transport treats it as a close signal for member sockets. |
| `room_renamed_event` | `fn room_renamed_event(old_room_id, next_room_id) -> ServerMessage` | `room:renamed`, published on the old slug's channel. |
| `room_kicked_event` | `fn room_kicked_event(room_id: &str) -> ServerMessage` | `room:kicked`; always published with a room target. |
| `presence_entries` | `fn presence_entries(&RoomState) -> Vec<PresenceEntry>` | One entry per participant, sorted by `(connected_at, user id)` so batches do not reorder the viewer strip. Uses `room::presence::presence_entry`. |

Every constructor returns a typed `ServerMessage` variant; nothing here
serializes, so a failure mode at this layer does not exist.

---

## dispatch/snapshot.rs

| Item | Signature | Behaviour |
| --- | --- | --- |
| `build_snapshot_message` | `fn build_snapshot_message(state: &RoomState, youtube_iframe_default: bool) -> ServerMessage` | `room:snapshot` with `snapshot_payload(state, default, is_permanent(state))`: public security block (no hash/salt), effective YouTube IFrame (room override over the default), display name, permanence, action log newest-first. |

No store reads: permanence and the payload come from the record and schema
helpers; the result is `ServerMessage::RoomSnapshot`.
