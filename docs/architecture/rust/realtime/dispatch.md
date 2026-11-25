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
| `presence_batch_event` | `fn presence_batch_event(room_id: &str, entries: Vec<PresenceEntry>) -> Value` | `presence:batch` envelope. |
| `control_changed` | `fn control_changed(before_revision: u64, after_revision: u64) -> bool` | `before != after`. |
| Re-exports | `join::{JoinPayload, JoinReject, SessionKind, capabilities_event, control_event, parse_join_payload, rejected_event, resolve_caller}`, `router::{HandlerId, INVALID_PAYLOAD_CODE, RATE_LIMITED_CODE, RouteOutcome, Router, error_event}`, `snapshot::build_snapshot_value` | Public surface for the transport and the API. |

The module doc lists S2C events "not yet emitted on a timer" (structure ticks,
local-media relay, preview/import results, `room:deleted` emission). That list
is stale: the ticker emits structure/control, preview results are emitted by
`hub::preview`, and deletion publishes `room:deleted` from
`hub`/`delete/request`.

---

## dispatch/join.rs

| Item | Shape / signature | Behaviour |
| --- | --- | --- |
| `JoinPayload` | `struct { room_id: Option<String>, user_id: Option<String>, user_secret: Option<String>, join_password: Option<String>, username: Option<String>, session_kind: SessionKind, initial_media_url: Option<String> }`, `Deserialize`, camelCase, `Default` | Validated payload. Unknown fields (including `controlToken`) are ignored. `room_id` absent/blank = create with a random slug. |
| `JOIN_USERNAME_MAX_CHARS` | `pub const usize = 64` | Display-name length bound. |
| `join_display_fields_valid` | `fn join_display_fields_valid(username: Option<&str>) -> bool` | Length bound only; absent or non-string fields are serde's concern. |
| `parse_join_payload` | `fn parse_join_payload(payload: &Value) -> Result<JoinPayload, String>` | `serde_json::from_value`; the error is the serde message. |
| `JoinReject` | `enum { PasswordRequired, InvalidPassword, CreateForbidden, SlugTaken, SlugInvalid, CustomSlugRequiresLogin, RateLimited, IdentityMismatch }` | `reason()` → snake_case wire codes (`password_required`, `invalid_password`, `create_forbidden`, `slug_taken`, `slug_invalid`, `custom_slug_requires_login`, `rate_limited`, `identity_mismatch`). `From<RejectReason>` maps `Unknown` → `SlugInvalid`. |
| `resolve_caller` | `fn resolve_caller(payload: &JoinPayload, account: Option<Caller>) -> Result<Caller, JoinReject>` | A pre-authenticated account caller wins (the WS layer supplies it); otherwise a non-blank `userId` plus non-empty `userSecret`; otherwise `IdentityMismatch` (never a silent anonymous join). |
| `check_password` | `pub(crate) fn check_password(state: &RoomState, given: Option<&str>) -> Result<(), JoinReject>` | No password set → `Ok`. Otherwise a non-empty candidate is required (`PasswordRequired`) and verified with the sync argon2 path (`InvalidPassword`). |
| `rejected_event` | `fn rejected_event(reason: JoinReject, room_id: Option<&str>) -> Value` | `room:join:rejected`. |
| `capabilities_event` | `fn capabilities_event(room_id, user_id, role: Role) -> Value` | `session:capabilities` without a viewer token. |
| `control_event` | `fn control_event(state: &RoomState) -> Value` | `room:control` structure payload. |
| `SessionKind` | re-export from schema | `room`, `player`, `control`, `embed`. |

---

## dispatch/join_core.rs

Pure join decisions shared by both backends: no store, no network, no argon2.
The shells do identity and persistence, then call these.

| Item | Signature | Behaviour |
| --- | --- | --- |
| `join_username` | `fn join_username(state: &RoomState, caller: &Caller, requested: Option<&str>) -> Option<String>` | Explicit username wins. An anonymous caller with none keeps the name it already has in this room, else gets a random petname slug. Accounts without a username get `None`. |
| `apply_join` | `fn apply_join(state: &mut RoomState, caller: &Caller, payload: &JoinPayload, now_ms: i64) -> Result<Role, JoinReject>` | Password gate first (`Err` leaves the state untouched). Role: owner by id match, else `default_join_role`. Builds a participant (`Participant::new(role, now)`, username above) and `add_participant` (clears `empty_since_ms`). Returns the role. |
| `join_events` | `fn join_events(state, room_id, caller, role, youtube_iframe_default) -> Vec<Value>` | The three success events: snapshot, capabilities, control. |

---

## dispatch/store_join.rs — store-backed join

| Item | Shape / signature | Behaviour |
| --- | --- | --- |
| `internal_error` (private) | `fn -> Value` | `room:error` `internal`. |
| `ClaimFailure` (private) | `enum { Rejected(JoinReject), Internal }` | Creation-path failure. |
| `join_existing_room` (private) | `async fn -> Result<Option<Vec<Value>>, ()>` | `get_state`: present → `join_room`; absent → `Ok(None)`; error → `Err(())`. |
| `register_created_room` (private) | `async fn(store, &RoomCreated) -> Result<(), ()>` | Only for `created: true`; `store.rooms.register_room(RoomRegistration{slug, owner_id, owner_kind, permanent, display_name, now_ms})`. Registry failure fails closed. |
| `log_admission` (private) | `fn(&RoomCreated)` | `debug!` outcome (`created`/`joined`), redacted slug, admission version. |
| `claim_room` (private) | `async fn -> Result<RoomCreated, ClaimFailure>` | `create_room`; rejection logs `debug!` and maps the reason to `JoinReject`; then `log_admission` and register. |
| `create_and_join` (private) | `async fn -> Vec<Value>` | Claim then `join_room`; failures return the rejection or `internal` event. |
| `handle_join_live` | `async fn handle_join_live(store, payload: &Value, account: Option<Caller>, config: &WsConfig, now_ms) -> Vec<Value>` | Parse (failure → `rejected_event(SlugInvalid, None)`), trim the requested slug, resolve the caller, then: no requested slug → create path; existing room → join it; missing room → create path; store error → `internal`. Returns exactly one failure event or snapshot + capabilities + control. |
| `join_room` (private) | `async fn -> Vec<Value>` | Anonymous identity: read the hash; `Some` → verify (`Ok(false)` → `IdentityMismatch`; task error → `internal`); `None` → `store_identity` (failure → `internal`). Then CAS `room_state_update` with `join_core::apply_join`; `Mutate(reason)` → the rejection event; any other error → `internal` (a room deleted or raced between the existence check and the update fails closed). Then `join_events`. |

```mermaid
flowchart TD
  A[parse payload] -->|bad| R1[join rejected slug_invalid]
  A --> B[resolve caller]
  B -->|no identity| R2[join rejected identity_mismatch]
  B --> C{slug given?}
  C -->|no| CREATE[create_and_join]
  C -->|yes| D{room exists?}
  D -->|yes| JOIN[join_room]
  D -->|no| CREATE
  D -->|store error| E[room error internal]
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
  CREATE --> L[decide + claim slug + register]
  L --> JOIN
```

Identity verification is awaited before the CAS; the password gate runs inside
the CAS mutation, so it is re-validated on every retry.

Note on blocking work: `check_password` calls the synchronous argon2id verify
(`identity::argon::verify_join_password`), so a room with a join password runs
the hash comparison on the async worker inside the CAS closure. The
`spawn_blocking` wrappers exist (`identity::argon`), but the join path does not
use the async variant.

---

## dispatch/router — message routing

`HandlerId` (`Clone, Copy, Debug, PartialEq, Eq, Hash`):

| Variant | Wire types |
| --- | --- |
| `Join` | `room:join` |
| `Playback(PlaybackOp)` | `playback:play`, `playback:pause`, `playback:seek`, `playback:rate`, `playback:loop:video`, `sponsorblock:cancel`, `sponsorblock:undo` |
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
`CursorPoint`, `ViewerPreferences`, `Reply(Vec<Value>)`.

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
| `error_event` | `fn error_event(code: &str, retry_after_ms: Option<u64>) -> Value` | `room:error` with optional backoff. |
| `error_event_with_reason` | `fn error_event_with_reason(code: &str, reason: &str) -> Value` | Same struct with a failure reason (resolver/preview failures). |

---

## dispatch/s2c.rs — remaining S2C constructors

| Item | Signature | Behaviour |
| --- | --- | --- |
| `admission_changed_event` | `fn admission_changed_event(&RoomState) -> Value` | `room:admission:changed`; the public admission view only (no hash/salt). |
| `capabilities_event_full` | `fn capabilities_event_full(room_id, user_id, role: Role, viewer_token: Option<&str>) -> Value` | `session:capabilities` with an optional `viewerToken`. |
| `room_deleted_event` | `fn room_deleted_event(room_id: &str) -> Value` | `room:deleted`; the transport treats it as a close signal for member sockets. |
| `room_renamed_event` | `fn room_renamed_event(old_room_id, next_room_id) -> Value` | `room:renamed`, published on the old slug's channel. |
| `room_kicked_event` | `fn room_kicked_event(room_id: &str) -> Value` | `room:kicked`; always published with a room target. |
| `presence_entries` | `fn presence_entries(&RoomState) -> Vec<PresenceEntry>` | One entry per participant, sorted by `(connected_at, user id)` so batches do not reorder the viewer strip. Uses `room::presence::presence_entry`. |

All constructors return `Value::Null` on a serialization failure (they never
panic).

---

## dispatch/snapshot.rs

| Item | Signature | Behaviour |
| --- | --- | --- |
| `build_snapshot_value` | `fn build_snapshot_value(state: &RoomState, youtube_iframe_default: bool) -> Value` | `room:snapshot` with `snapshot_payload(state, default, is_permanent(state))`: public security block (no hash/salt), effective YouTube IFrame (room override over the default), display name, permanence, action log newest-first. |

No store reads: permanence and the payload come from the record and schema
helpers. `Value::Null` on serialization failure.
