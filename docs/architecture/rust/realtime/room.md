# room — record helpers, CAS store writes, ownership, gate, security

Files in scope:

| File | Lines |
| --- | --- |
| `crates/realtime/src/room/mod.rs` | 18 |
| `crates/realtime/src/room/state.rs` | 59 |
| `crates/realtime/src/room/store.rs` | 210 |
| `crates/realtime/src/room/ownership.rs` | 109 |
| `crates/realtime/src/room/actionlog.rs` | 122 |
| `crates/realtime/src/room/gate.rs` | 133 |
| `crates/realtime/src/room/security.rs` | 144 |
| `crates/realtime/src/room/display_name.rs` | 57 |
| `crates/realtime/src/room/moderation.rs` | 72 |
| `crates/realtime/src/room/participant_kick.rs` | 150 |
| `crates/realtime/src/room/participant_role.rs` | 128 |

`room/mod.rs` only declares submodules. The record itself (`RoomState`,
`Participant`, `PlaylistItem`, `ActionLogEntry`, `Role`, `OwnerKind`,
`RoomSecurity`, `PlaybackWait`, `SponsorPlayback`, ...) lives in
`crates/schema/src/room`.

Note: the header comment of `room/state.rs` refers to `crate::ownership`; the
real path is `crate::room::ownership` (stale reference, no `ownership` module
at crate root).

---

## room/state.rs — pure state helpers

Owns: nothing; operates on `&mut RoomState`. Depends on
`bakawatch_schema::room`.

| Item | Signature | Behaviour / effects |
| --- | --- | --- |
| `now_ms` | `fn now_ms() -> i64` | Wall clock in unix millis; `0` when the clock is before the epoch; clamped to `i64::MAX`. Callers pass this value into the pure helpers, which keep playback and wait arithmetic in integer millis. A stamp on the record is the same reading as an instant, `bakawatch_schema::instant::from_unix_millis(now_ms)`. |
| `add_participant` | `fn add_participant(state: &mut RoomState, user_id: &str, participant: Participant, now_ms: i64)` | Insert-or-replace a participant; clears `empty_since` (joining means not empty); stamps `updated_at`. Never touches owner fields. |
| `remove_participant` | `fn remove_participant(state: &mut RoomState, user_id: &str, now_ms: i64) -> Option<Participant>` | Removes the row and the user's playback pointer; when the last participant leaves, stamps `empty_since = now`; stamps `updated_at` only when a row was removed. Owner fields unchanged. Returns the removed row. |
| `append_action_log` | `fn append_action_log(state: &mut RoomState, entry: ActionLogEntry, limit: usize)` | Push then `drain(..excess)` so at most `limit` entries remain; `limit = 0` keeps the log empty. |

---

## room/store.rs — CAS update loop and pub/sub decoding

Purpose: the only fenced read-modify-write for concurrent room writers, plus
the decoder for `room:{id}:state` pub/sub payloads. Reads through
`LiveRoomsRepo::get_state` (merged SQL + Valkey record), writes through
`LiveRoomsRepo::update_locked` (the read-modify-write runs under the room's commit
lock; both halves are fenced, and it publishes on success).

Depends on: `bakawatch_store::{Store, room_state::{CasOutcome,
RoomStoreError}}`, `bakawatch_schema::room`, `crate::room::ownership`
(`OwnerKindResolver`), `serde`, `serde_json`, `thiserror`.

### Constants and types

| Item | Shape | Notes |
| --- | --- | --- |
| `ROOM_STATE_CAS_MAX_ATTEMPTS` | `pub const usize = 8` | Conflict budget; exhaustion maps to the transient `internal` nack. |
| `StatePublishEnvelope` (private) | `struct { revision: u64, state: Option<RoomState> }`, `Deserialize` | Typed envelope `{"revision": N, "state": {...} | null}`. `state` uses `deserialize_lenient_room_state`. |
| `deserialize_lenient_room_state` (private) | `fn<'de, D>(D) -> Result<Option<RoomState>, D::Error>` | `null`/missing → `None`; valid state → `Some`; corrupt/wrong type → `None` instead of failing the envelope. |
| `RoomStateUpdateError<E>` | `enum { NotFound, Conflict, Store(#[from] RoomStoreError), Mutate(E), Unavailable }` | `Display`: `room not found`, `room state write conflict`, transparent store, `room state mutation refused the write`, `room backend unavailable`. |
| `ConflictCount` (private) | `struct { span: tracing::Span, conflicts: usize }` | Counts lost races, records `attempts` on the `room.cas` span, logs `debug!` per retry, `warn!` on exhaustion. |
| `StoreOwnerKindResolver<'a>` | `struct { store: &'a Store }` | `OwnerKindResolver` over the accounts schema. |

### Functions

| Item | Signature | Behaviour |
| --- | --- | --- |
| `decode_state_message` | `fn decode_state_message(payload: &str) -> Option<(u64, Option<RoomState>)>` | Parses the JSON value, rejects non-objects (serde structs also accept sequences), then the envelope. `None` for unparsable payloads. |
| `room_state_update_with` | `async fn room_state_update_with<T, E, L, C, M, LoadFut, CasFut>(load: L, cas: C, mutate: M) -> Result<(RoomState, T), RoomStateUpdateError<E>>` | The generic loop. Opens a `room.cas` info span (`attempts` field). Per attempt: load (absent → `NotFound`), clone, `mutate` (`Err` → `Mutate`, no attempt consumed), skip the write when the record equals the loaded one (true no-op: no revision bump, no publish), set `revision = expected + 1`, CAS. `Applied(saved)` returns the stored record; `Missing` → `NotFound`; `Conflict` counts and retries until the budget, then `Conflict`. |
| `retries_exhausted` | `fn retries_exhausted<E>(attempts: usize) -> RoomStateUpdateError<E>` (private) | `warn!` then `Conflict`. |
| `room_state_update` | `async fn room_state_update<T, E>(store: &Store, room_id: &str, mutate: impl FnMut(&mut RoomState) -> Result<T, E>) -> Result<(RoomState, T), RoomStateUpdateError<E>>` | The live wrapper: `store.live.update_locked`, which runs the read and the write under the room's commit lock. `Conflict`/`Busy` are retried up to 8 times; a refused mutation and a commit error return at once. Each call touches the store's SQL half and its Valkey half; uncontended it is one load plus one CAS, and the CAS publishes the merged record on success. |
| `StoreOwnerKindResolver::new` | `fn new(store: &'a Store) -> Self` | Borrow a store. |
| `StoreOwnerKindResolver::resolve_owner_kind` | `async fn(&self, user_id: &str) -> Result<OwnerKind, SqlStoreError>` | `store.accounts.find_by_uid(user_id)`; `Some` → `OwnerKind::User`, `None` → `OwnerKind::Anonymous`. |

```mermaid
flowchart TD
  A[load room] -->|absent| N[NotFound]
  A -->|ok| B[clone + mutate]
  B -->|Err| M[Mutate E]
  B -->|ok| C{record changed?}
  C -->|no| OK[return loaded record and value]
  C -->|yes| D["revision = expected + 1"]
  D --> E{CAS}
  E -->|Applied| OK2[return stored record and value]
  E -->|Missing| N
  E -->|Conflict| F{attempts >= 8?}
  F -->|no| A
  F -->|yes| X[Conflict]
```

Side effects: one store read + one write per attempt; the store publishes the
merged record on the room state channel on a successful CAS (inside
`cas_state`). Errors: see `RoomStateUpdateError` above.

---

## room/ownership.rs — the only owner-changing path

Purpose: ownership lives in the room record and moves only on prune/cleanup to
the earliest connected moderator, then the earliest connected guest. Transient
disconnect never moves it.

Depends on: `crate::room::state::append_action_log`,
`bakawatch_schema::room::{ActionLogEntry, OwnerKind, Role, RoomState}`,
`serde_json::json`.

| Item | Signature | Behaviour / effects |
| --- | --- | --- |
| `OWNERSHIP_TRANSFERRED_ACTION` | `pub const &str = "ownership.transferred"` | Action-log action for every ownership change. |
| `transfer_ownership` | `fn transfer_ownership(state: &mut RoomState, new_owner_id: &str, new_owner_kind: OwnerKind, now_ms: i64, action_log_limit: usize)` | Replaces `owner_id`, sets `owner_kind`, `owner_updated_at`, `updated_at`, increments `generation`. Promotes the new owner's participant row to `Role::Owner` when present. Previous owner keeps its role (demotion is a separate op). Appends one log entry with `{previousOwnerId, newOwnerId}`. Pure. |
| `prune_successor` | `fn prune_successor(state: &RoomState) -> Option<String>` | Earliest connected moderator (excluding the current owner), else earliest connected guest; `None` when nobody can take it. Ties depend on `connected_at` only; ordering among equal stamps follows map iteration (unstable). |
| `OwnerKindResolver` | `trait { type Error; fn resolve_owner_kind(&self, user_id: &str) -> impl Future<Output = Result<OwnerKind, Self::Error>> + Send; }` | Trait seam so tests fake the accounts lookup. Production impl: `room::store::StoreOwnerKindResolver`. |
| `transfer_ownership_on_prune` | `async fn transfer_ownership_on_prune<R: OwnerKindResolver>(state: &mut RoomState, resolver: &R, now_ms: i64, action_log_limit: usize) -> Result<Option<String>, R::Error>` | Picks the successor, resolves its kind, transfers. `Ok(None)` when nothing changed; resolver errors propagate. |

Side effects: mutates state only; the caller persists (fenced CAS write) and
fans out.

---

## room/actionlog.rs — log constructors and the snapshot view

Purpose: bounded-log helpers, transfer entries, and moderation entries.
The `TransferReason` enum now lives in
`bakawatch_schema::room::action_detail` (it is part of the stored detail).

Depends on: `crate::room::ownership::OWNERSHIP_TRANSFERRED_ACTION`,
`crate::room::state::append_action_log`,
`bakawatch_schema::room::action_detail`.

| Item | Signature | Behaviour |
| --- | --- | --- |
| `action_log_limit` | `fn action_log_limit(configured_limit: u32) -> usize` | Clamps to `1..=1000` and casts. Never reads config itself. |
| `append_with_limit` | `fn append_with_limit(state: &mut RoomState, entry: ActionLogEntry, configured_limit: u32)` | `append_action_log` with the clamped limit. Used by playback, playlist and moderation reducers. |
| `transfer_detail` | `fn transfer_detail(old_owner_id: &str, new_owner_id: &str, reason: Option<TransferReason>) -> ActionLogDetail` | `OwnershipTransferredDetail` with old/new ids and the optional reason. |
| `participant_kick_entry` | `fn participant_kick_entry(actor_id: &str, target_id: &str, role: Role, at: i64) -> ActionLogEntry` | Actor set; `ParticipantKick` detail `{targetId, role}` (the removed role). |
| `participant_role_entry` | `fn participant_role_entry(actor_id: &str, target_id: &str, role: Role, at: i64) -> ActionLogEntry` | Actor set; `ParticipantRole` detail `{targetId, role}` (the new role). |
| `transfer_entry_with_reason` | `fn transfer_entry_with_reason(old_owner_id, new_owner_id, reason, at: i64) -> ActionLogEntry` | Ownership-transfer entry with old/new/reason. |
| `record_ownership_transfer` | `fn record_ownership_transfer(state: &mut RoomState, old_owner_id: &str, new_owner_id: &str, reason: TransferReason, at: i64, configured_limit: u32)` | Appends a transfer entry. Additive to `transfer_ownership`; used at call sites that move the owner themselves. |

Note: `docs/actionlog` mentions `ActionLogSnapshotEntry` and
`action_log_newest_first`; neither exists in this file — the newest-first view
is built in `crates/schema` (`bakawatch_schema::room::action_log_newest_first`,
used by `dispatch::snapshot`). Doc header is stale.

---

## room/gate.rs — role gate for WS message types

Purpose: pure predicates over (`SessionKind`, `Role`). `player`/`control`
sessions carry no token, so only the identity's room role decides; `embed`
follows the `room` rule.

Depends on: `crate::dispatch::join::SessionKind`, `bakawatch_schema::room::Role`.

| Item | Signature | Behaviour |
| --- | --- | --- |
| `UNAUTHORIZED_CODE` | `pub const &str = "unauthorized"` | `room:error` code. |
| `OpClass` | `enum { Mutate, ManageSecurity }` | Mutation class of a C2S type. |
| `op_class_for` | `fn op_class_for(msg_type: &str) -> Option<OpClass>` | `room:delete` → `ManageSecurity`. Playback commands, `sponsorblock:cancel/undo`, `playlist:select`, `playlist:item:error/duration/title`, `playlist:preview`, `seek:preview`, `viewer:media:preferences`, `local-media:chunk/ready` → `Mutate`. Everything else (including `room:join`, `playlist:advance`, `participant:update`, `local-media:webrtc:signal`) → `None` (not gated here). |
| `can_mutate` | `fn can_mutate(_session_kind: SessionKind, role: Role) -> bool` | `Owner | Moderator`. |
| `authorize_advance` | `fn authorize_advance(role: Role, reason: &str) -> bool` | `skip` needs `can_mutate`; `ended` is allowed for every role; unknown reasons `false`. Runs in the transport; the advance op adds the duration check. |
| `can_manage_security` | `fn can_manage_security(_session_kind: SessionKind, role: Role) -> bool` | `Owner` only. |
| `authorize` | `fn authorize(session_kind: SessionKind, role: Role, msg_type: &str) -> bool` | `None` class → `true`; `Mutate` → `can_mutate`; `ManageSecurity` → `can_manage_security`. |

Side effects: none.

---

## room/security.rs — join passwords, default role, participant role

Purpose: mutations of `RoomState::room_security` and of participant roles. No
authorization here; callers verify first (REST handlers, WS dispatch). Clients
never see the hash or salt (`public_projection` in schema).

Depends on: `bakawatch_schema::room::{Role, RoomState}`, `thiserror`.

| Item | Signature | Behaviour |
| --- | --- | --- |
| `RoomSecurityError` | `enum { Hash(String), EmptyPassword, InvalidDefaultRole }` | `password hashing failed: {0}`, `join password must not be empty`, `default join role must be guest or moderator, not owner`. `PartialEq, Eq`. |
| `ParticipantRoleError` | `enum { UnknownParticipant, CannotChangeOwner }` | Wire `target_not_in_room` / `cannot_change_owner`. |
| `apply_join_password` | `fn apply_join_password(state: &mut RoomState, phc_hash: String, salt: Option<String>, now_ms: i64)` | Stores hash+salt, enables the password, stamps `join_password_updated_at`, calls `bump_admission`. |
| `clear_join_password` | `fn clear_join_password(state: &mut RoomState, now_ms: i64)` | Clears hash+salt, disables, stamps, bumps admission. |
| `set_default_role` | `fn set_default_role(state: &mut RoomState, role: Role, now_ms: i64) -> Result<(), RoomSecurityError>` | Rejects `Role::Owner`; otherwise sets and bumps admission. |
| `set_participant_role` | `fn set_participant_role(state: &mut RoomState, target_id: &str, role: Role, now_ms: i64) -> Result<(), ParticipantRoleError>` | Target must exist (`UnknownParticipant`); must not be the persisted owner (`CannotChangeOwner`); sets the role and `updated_at`. No admission bump, no revision bump. |
| `set_youtube_iframe` | `fn set_youtube_iframe(state: &mut RoomState, enabled: Option<bool>, now_ms: i64)` | Per-room override: `Some(on/off)` pins, `None` falls back to the server default. Touches `updated_at`; no admission change. |
| `bump_admission` | `fn bump_admission(state: &mut RoomState, now_ms: i64)` | `admission_version += 1` (saturating) and `updated_at = now`. Public so `bakawatch-ws` can reuse it. |

Side effects: state only. Errors: as listed. Callers fan out
`room:snapshot` and `room:admission:changed`.

---

## room/display_name.rs — optional display name

Depends on: `bakawatch_schema::room::RoomState`, `thiserror`.

| Item | Signature | Behaviour |
| --- | --- | --- |
| `DisplayNameError` | `enum { TooLong, InvalidCharacters }` | `display name must be at most 64 characters`, `... must not contain control characters`. |
| `MAX_ROOM_DISPLAY_NAME_LEN` | `pub const usize = 64` | Character count, not bytes. |
| `set_display_name` | `fn set_display_name(state: &mut RoomState, name: Option<&str>, now_ms: i64) -> Result<(), DisplayNameError>` | Trims; blank/`None` clears to the slug; rejects >64 chars and control characters; stamps `updated_at`. No admission bump, no revision bump. |

Note: the module header says the WS dispatch authorizes and then calls it, but
display names now arrive through `PATCH /api/rooms/{id}/settings`
(`room::settings::validate::apply_patch_with`). The authorization boundary statement
still holds for the module.

---

## room/moderation.rs — identity step for REST moderation calls

Depends on: `crate::identity::stored_identity_matches`,
`bakawatch_schema::room::caller::Caller`, `bakawatch_store::Store`.

| Item | Signature | Behaviour |
| --- | --- | --- |
| `ActorError` | `enum { Forbidden, Unauthorized, Internal }` | No session and no usable pair; anonymous secret mismatch; backend failure. |
| `resolve_actor` | `async fn resolve_actor<F>(store: &Store, saved: &RoomState, session_actor: F, anonymous: Option<(&str, &str)>) -> Result<Caller, ActorError>` where `F: Future<Output = Result<Option<Caller>, ()>>` | Awaits `session_actor` after the room lookup; a session caller wins; otherwise the pair must have non-blank id and non-empty secret (`Forbidden` otherwise). Anonymous callers are proven against `store.live.identity_hash(room_id, user_id)` with `stored_identity_matches` → `Unauthorized` on mismatch, `Internal` on a store read failure. |

Side effects: one Valkey hash read for anonymous callers.

---

## room/participant_kick.rs — kick a participant

Purpose: enforce who may kick (owner: anyone but self; moderator: guests
only), remove the row, log `participant.kick`, and publish the removal. A
kicked user may rejoin immediately.

Depends on: `crate::dispatch::presence_batch_event`,
`crate::dispatch::s2c::{presence_entries, room_kicked_event}`,
`crate::hub::{RoomHub, changes::publish_room_changed}`,
`crate::room::actionlog`, `crate::room::lifecycle::delete::check_owner`,
`crate::room::moderation::{ActorError, resolve_actor}`, `crate::room::state`,
`bakawatch_schema`, `bakawatch_store::Store`.

| Item | Signature | Behaviour |
| --- | --- | --- |
| `KickRefusal` | `enum { Forbidden, Unauthorized, RoomNotFound, TargetNotInRoom, CannotKickSelf, Internal }` | Mapped by the API to HTTP statuses. |
| `KickAttempt<'a, F>` | `struct { room_id: &'a str, target: &'a str, session_actor: F, anonymous: Option<(&'a str, &'a str)>, action_log_limit: u32 }` | One request as the API received it; `target` is trimmed inside. |
| `may_kick` (private) | `fn may_kick(actor_is_owner: bool, actor_role: Option<Role>, target_role: Role) -> bool` | Owner: anyone; moderator: guests only. |
| `apply_kick` | `async fn apply_kick<F>(store: &Store, hub: Option<&RoomHub>, attempt: KickAttempt<'_, F>) -> Result<RoomState, KickRefusal>` | Loads the room (`RoomNotFound`/`Internal`), resolves the actor, checks owner via `check_owner`, requires owner or moderator, trims and validates the target (non-empty, not self, participant), applies `may_kick`, then mutates a clone: `remove_participant` + `participant_action_entry("participant.kick", ...)`, the fenced CAS write, and finally publishes `room:kicked` (targeted to the kicked user, first), `room:snapshot` + `room:admission:changed` (`publish_room_changed`), and `presence:batch`. |

Side effects: one fenced CAS write; two room-wide publishes and one
targeted publish when a hub is present; one action-log entry.
Errors: `KickRefusal`.

---

## room/participant_role.rs — role change over REST

Purpose: owner-only role change; publishes the new capabilities to the target
and the snapshot to the room.

Depends on: `crate::room::actionlog`,
`crate::room::moderation::{ActorError, resolve_actor}`,
`crate::room::security::{ParticipantRoleError, set_participant_role}`,
`crate::room::state::now_ms`, `crate::dispatch::join::capabilities_event`,
`crate::hub::{RoomHub, changes::publish_room_changed}`,
`crate::room::lifecycle::delete::check_owner`, `bakawatch_store::Store`.

| Item | Signature | Behaviour |
| --- | --- | --- |
| `RoleRefusal` | `enum { InvalidPayload, Forbidden, Unauthorized, RoomNotFound, TargetNotInRoom, CannotChangeOwner, Internal }` | API status mapping. |
| `RoleAttempt<'a, F>` | `struct { room_id, target, role: Role, session_actor: F, anonymous, action_log_limit: u32 }` | One request. |
| `set_role` | `async fn set_role<F>(store: &Store, hub: Option<&RoomHub>, attempt: RoleAttempt<'_, F>) -> Result<RoomState, RoleRefusal>` | Loads the room, resolves the actor, requires owner (`check_owner`), rejects `Role::Owner` (`InvalidPayload`) and a blank target, applies `set_participant_role`, appends `participant.role`, fenced CAS write, then publishes `room:snapshot` + `room:admission:changed` and a targeted `session:capabilities` with the new role. |

Side effects: one fenced CAS write; snapshot/admission fan-out plus one
targeted capabilities event. Errors: `RoleRefusal`.

Owner succession is driven by `room::lifecycle::prune` (see
[room-lifecycle.md](room-lifecycle.md), section `prune.rs`): the
departure path queues the room, and the pass calls `transfer_ownership_on_prune`
with the SQL-backed `AccountKind` resolver.
