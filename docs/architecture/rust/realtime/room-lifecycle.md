# room/lifecycle — admission, slugs, creation, deletion, sweep

Files:

| File | Lines |
| --- | --- |
| `crates/realtime/src/room/lifecycle/mod.rs` | 7 |
| `crates/realtime/src/room/lifecycle/admission/mod.rs` | 123 |
| `crates/realtime/src/room/lifecycle/admission/create.rs` | 154 |
| `crates/realtime/src/room/lifecycle/slugs.rs` | 112 |
| `crates/realtime/src/room/lifecycle/delete/mod.rs` | 244 |
| `crates/realtime/src/room/lifecycle/delete/request.rs` | 99 |
| `crates/realtime/src/room/lifecycle/sweep.rs` | 227 |

Depends on: `bakawatch_store` (live repo, rooms repo, media repo, admin/audit,
slugs helpers, Valkey keys), `bakawatch_schema::room`, `crate::config::WsConfig`,
`crate::identity::stored_identity_matches`,
`crate::dispatch::s2c::room_deleted_event`, `crate::hub::RoomHub`,
`bakawatch_telemetry::redact`.

---

## admission/mod.rs — pure create/join decision

| Item | Shape / signature | Behaviour |
| --- | --- | --- |
| `SlugMode` | `enum { Random, Custom(String) }` | Random = server-generated petname slug; custom = already trimmed/lowercased/validated. |
| `Admission` | `enum { Join, Create { slug_mode: SlugMode }, Reject(RejectReason) }` | Decision for a `room:join`. |
| `RejectReason` | `enum { CreateForbidden, SlugInvalid, SlugTaken, CustomSlugRequiresLogin, Unknown }` | `reason()` → `create_forbidden`, `slug_invalid`, `slug_taken`, `custom_slug_requires_login`, `unknown`. Implements `Display` as the same string. |
| `decide` | `fn decide(caller: &Caller, requested_slug: Option<&str>, room_exists: bool, config: &WsConfig) -> Admission` | Existing room → `Join` always. Missing room: anonymous with `allow_anonymous == false` → `CreateForbidden`; anonymous with a non-blank slug → `CustomSlugRequiresLogin`; anonymous with none → random create; account with none → random create; account with a slug → normalize (`SlugInvalid` on failure) then custom create. |

Decision table:

| Room exists | Caller | Slug | Result |
| --- | --- | --- | --- |
| yes | any | any | `Join` |
| no | anonymous | — | `Create{random}` if `allow_anonymous`, else `Reject(CreateForbidden)` |
| no | anonymous | given | `Reject(CustomSlugRequiresLogin)` (or `CreateForbidden` first when anonymous creation is off) |
| no | account | none | `Create{random}` |
| no | account | valid | `Create{Custom(normalized)}` |
| no | account | invalid | `Reject(SlugInvalid)` |

Reads only `config.allow_anonymous`.

---

## admission/create.rs — store-backed creation

| Item | Shape / signature | Behaviour |
| --- | --- | --- |
| `RoomCreated` | `struct { slug: String, state: RoomState, created: bool }` (`Clone, Debug, PartialEq`) | `created: false` means the slug was already claimed and the caller joins that record. |
| `AdmissionError` | `enum { Rejected(RejectReason), Store(#[from] StoreError), RoomStore(#[from] RoomStoreError) }` | `reason()` → the reject reason's code, or `internal`. `From<SlugError>` maps `Invalid` → `SlugInvalid`, `Taken`/`RetriesExhausted` → `SlugTaken`, store/room errors through. |
| `create_room` | `async fn create_room(store: &Store, caller: &Caller, requested_slug: Option<&str>, config: &WsConfig) -> Result<RoomCreated, AdmissionError>` | Runs `decide(..., room_exists=false)` (`Join` is unreachable there). Builds the state with `create_room_state(slug, owner_id, owner_kind, now_ms)`, sets `permanent` (custom = true, random = false) and serializes. **Custom**: an existing record joins (`created:false`); otherwise `claim_custom_slug`; a lost race re-loads the winner and joins; a winner row that is missing/unreadable → `Rejected(SlugTaken)`. **Random**: `claim_random_slug` with a per-candidate state builder, then loads the record; missing → `Rejected(SlugTaken)`. |

Side effects: atomic slug claim (`SET NX` + `room:index` + owner set, inside
the store), reads. Errors: `AdmissionError`.

---

## slugs.rs — validation, generation, atomic claim

Custom slugs: trimmed, lowercased, `[a-z0-9_-]`, `1..=128` chars, reserved
names excluded. Random slugs: `petname 3.2.0` adverb–adjective–noun with `-`,
always within the custom charset.

| Item | Shape / signature | Behaviour |
| --- | --- | --- |
| `CLAIM_MAX_ATTEMPTS` | `pub const usize = 8` | Random-claim attempts. |
| `SlugError` | `enum { Invalid, Taken, RetriesExhausted, Store(StoreError), Room(RoomStoreError) }` | `reason()` → `slug_invalid`, `slug_taken` (Taken/RetriesExhausted), `internal` (store/room). |
| `normalize_custom_slug` | `fn normalize_custom_slug(raw: &str) -> Result<String, SlugError>` | Delegates to `bakawatch_store::slugs::normalize_custom_slug`; failure maps to `Invalid`. |
| `claim` (private) | `async fn claim(store, slug, state_json) -> Result<bool, SlugError>` | `store.live.claim_slug`. One atomic Lua step: `SET NX room:{id}:state`, `SADD room:index`, and `SADD user:{uid}:rooms` when the stored JSON is user-owned. |
| `claim_custom_slug` | `async fn claim_custom_slug(store, raw, state_json) -> Result<String, SlugError>` | Normalize then claim; `Taken` on a loss. |
| `claim_random_slug` | `async fn claim_random_slug(store, make_state: impl Fn(&str) -> Result<String, RoomStoreError>) -> Result<String, SlugError>` | Up to 8 candidates: generate, `is_valid_slug` (defensive), serialize (`Room` error surfaces), claim. `RetriesExhausted` after the loop. |
| `release_slug` | `async fn release_slug(store, slug) -> Result<(), SlugError>` | `store.live.release_slug`: removes from `room:index` and deletes `room:{id}:state` atomically. Called by deletion. |

Side effects: Valkey writes as described. Errors: `SlugError`.

---

## delete/mod.rs — full room deletion

Purpose: remove every key family of a room: state JSON, identity hashes,
presence hash, local-media meta/blocks plus per-user owner sets (via
`media:local:room:{room}:ids`), playlist previews (via
`playlist:room:{room}:previews`, one script per sweep), local-media viewer
capabilities (via `viewer:{room}:members`), then the registry entries:
`room:index`, the owner's `user:{uid}:rooms` row for user-owned rooms,
`room:pending-prunes`, and the SQL registry row. Proxy tokens need no sweep:
the media proxy checks the room state key, so tokens of a deleted room are
rejected. No keyspace SCAN is used.

| Item | Shape / signature | Behaviour |
| --- | --- | --- |
| `DeleteOutcome` | `enum { Deleted }` (`Clone, Copy`) | Only success variant. |
| `DeleteError` | `enum { NotFound, Forbidden, Store(String) }` | `code()` → `room_not_found`, `unauthorized`, `internal`. |
| `confirm_matches` | `fn confirm_matches(state: &RoomState, confirm: &str) -> bool` | `state.room_id == confirm`; shared by HTTP and WS paths. |
| `is_site_admin` | `fn is_site_admin(actor: &Caller) -> bool` | `Caller::Account { site_role: Admin, .. }` only. |
| `delete_audit_entry` | `fn delete_audit_entry(actor: &str, room_id: &str, now_secs: u64) -> String` | JSON `{actor, action: "room.delete", target, time}` for `audit:admin`. |
| `check_owner` | `async fn check_owner(store, state, actor) -> Result<bool, DeleteError>` | Id match; account owners pass; anonymous owners verify against `store.live.identity_hash` (`Store` error on a read failure). Used by kick, role change, settings, delete. |
| `delete_room` | `async fn delete_room(store, room_id, actor) -> Result<DeleteOutcome, DeleteError>` | Loads state (`NotFound`), checks owner or admin (`Forbidden`), `remove_room_data`, `store.rooms.remove_room`, and when an admin deletes someone else's room appends one audit entry. Logs `info!` with redacted room and actor (never the display name). |
| `remove_room_data` | `async fn remove_room_data(store, room_id, state) -> Result<(), DeleteError>` | Builds the garbage list: state key, identity key, presence key; `take_room_media` → `local_media` + `local_media_blocks` keys per id; `take_room_previews` → `playlist_preview` keys per id; `delete_keys`. Then `store.media.viewer_delete_room`, `remove_from_index(room_id, owner_uid)` (owner uid only when `owner_kind == User`), `remove_from_pending`. No ownership check; used by the sweeper too. |
| `now_secs` (private) | `fn now_secs() -> u64` | Audit timestamps, second resolution. |

`take_room_media` / `take_room_previews` pop the per-room index sets, so a
second call sees nothing.

---

## delete/request.rs — HTTP delete driver

| Item | Shape / signature | Behaviour |
| --- | --- | --- |
| `RequestError` | `enum { NotFound, Forbidden, ConfirmMismatch, Internal }` | API status mapping. |
| `DeleteAttempt<'a, F>` | `struct { room_id, confirm: &'a str, session_actor: F, anonymous }` | One request. |
| `request_delete` | `async fn request_delete<F>(store, hub: Option<&RoomHub>, attempt: DeleteAttempt<'_, F>) -> Result<(), RequestError>` | Loads the room; resolves the session/anonymous actor (`Forbidden` when neither); `check_owner` or `is_site_admin`; `confirm_matches` (`ConfirmMismatch`); `delete_room`; on success publishes `room:deleted` to the room and `hub.registry().remove_room(room_id)` so member sockets are dropped. |

---

## sweep.rs — temporary-room sweeper

Random-slug rooms are temporary: once empty for `TEMP_ROOM_EMPTY_TTL_MS`
(24 h) they are deleted. Candidates come from the SQL registry
(`sweep_candidates(cutoff)`), permanence is the guard; each candidate is
rechecked against live Valkey (canonical): no participants and
`empty_since_ms` past the cutoff. A stale registry row (live state gone) is
removed from the registry and counts as kept. Socket liveness keeps a room.

| Item | Shape / signature | Behaviour |
| --- | --- | --- |
| `TEMP_ROOM_EMPTY_TTL_MS` | `pub const i64 = 24 * 60 * 60 * 1000` | Empty age that makes a temporary room sweepable. |
| `DEFAULT_SWEEP_INTERVAL_SECS` | `pub const u64 = 600` | Default pass interval. |
| `SweepOutcome` | `struct { checked: usize, deleted: usize }` (`Default, Copy`) | One pass. |
| `SweepError` | `enum { Registry(SqlStoreError), Store(DeleteError) }` | The next tick retries. |
| `sweepable` | `fn sweepable(state: &RoomState, now_ms: i64) -> bool` | Not permanent, no participants, and `empty_since_ms` at least 24 h old; a record without the stamp is kept. |
| `load_live_state` (private) | `async fn -> Result<Option<RoomState>, SweepError>` | `get_state`, mapping failures to `Store`. |
| `drop_stale_row` (private) | `async fn(store, room_id) -> Result<bool, SweepError>` | `rooms.remove_room`; always `Ok(false)`. |
| `delete_if_sweepable` (private) | `async fn(store, room_id, live, now_ms) -> Result<bool, SweepError>` | `remove_room_data` + `rooms.remove_room`; `debug!` `temporary room swept` (redacted). |
| `sweep_candidate` (private) | `async fn(store, candidate, now_ms, is_live: &(dyn Fn(&str) -> bool + Send + Sync)) -> Result<bool, SweepError>` | Registry permanence or socket liveness → keep; else live recheck; stale row → drop. |
| `log_sweep`, `log_sweep_deleted`, `log_sweep_empty` (private) | logging | Counts only at `info`/`debug`; never slugs. |
| `sweep_once` | `async fn sweep_once(store, now_ms, is_live: &(dyn Fn(&str) -> bool + Send + Sync)) -> Result<SweepOutcome, SweepError>` | One pass: candidates, per-candidate handling, logging. Idempotent. |
| `spawn_sweep_task_with_shutdown` | `fn spawn_sweep_task_with_shutdown<L, Fut>(store: Store, interval: Duration, shutdown: watch::Receiver<bool>, live_rooms: L) -> JoinHandle<()>` where `L: Fn() -> Fut + Send + Sync + 'static`, `Fut: Future<Output = HashSet<String>> + Send` | Runs a pass immediately, then sleeps `interval` or until shutdown. Store failures `warn!` and retry next tick. `live_rooms` snapshots rooms with connected sockets before each pass. See [workers-seen.md](workers-seen.md). |

---

## Room lifecycle state machine

```mermaid
stateDiagram-v2
  [*] --> Claimed: create_room wins the slug claim
  Claimed --> Live: participant joins (empty_since_ms cleared)
  Live --> Empty: last participant leaves (empty_since_ms stamped)
  Empty --> Live: participant joins
  Empty --> Swept: temporary and empty >= 24 h and not live on sockets
  Live --> Deleted: owner or site admin delete + confirm
  Empty --> Deleted: owner or site admin delete + confirm
  Claimed --> Deleted: owner or site admin delete + confirm
  Swept --> [*]
  Deleted --> [*]
  Live --> Renamed: PATCH settings slug (owner account, permanent room)
  Renamed --> Live: same record under the new slug
```

Notes:
- "Claimed" and "Live" are not stored states; both are a record with
  `participants`.
- Permanence is `permanent` on the record (`is_permanent` in the store also
  applies the migration rule for old custom slugs). Only temporary rooms are
  swept.
- Rename is refused when the new slug is taken (`SlugTaken`) and rolls the
  record back.
- Deletion is refused unless the caller owns the room or is a site admin, and
  the `confirm` value equals the slug.
- The socket registry drops a deleted room's membership
  (`RoomRegistry::remove_room`) after the `room:deleted` publish.

## prune.rs — owner succession

Purpose: move ownership to a connected successor when the owner stays away.
`schedule_owner_prune` (called by the departure path when the owner leaves)
queues the room in `room:pending-prunes` for 60 s, or at once when the owner
account is gone. `prune_once` (timer, every 5 s) settles the due rooms through
`transfer_ownership_on_prune` and `cas_state`. Rooms with no successor, rooms
whose owner came back, and rooms without state leave the queue unchanged.

| Item | Signature | Behaviour |
| --- | --- | --- |
| `OWNER_PRUNE_GRACE_MS` | `const i64 = 60_000` | Grace from the owner's departure to succession. |
| `PRUNE_PASS_INTERVAL` | `const Duration = 5 s` | Timer period of the prune pass. |
| `AccountKind` | `struct { store: Store }`, `impl OwnerKindResolver` | Production resolver: an account row is `User`, otherwise `Anonymous` (SQL). |
| `schedule_owner_prune` | `async fn (store, room_id, owner_id, owner_kind, now) -> Result<(), PruneError>` | Queues the room; due at `now` for a user owner whose account is gone. |
| `prune_once` | `async fn (store, now, configured_action_log_limit: u32) -> Result<PruneOutcome, PruneError>` | One pass over at most 100 due rooms. |
| `spawn_prune_task_with_shutdown` | `fn (store, interval, shutdown, configured_action_log_limit) -> JoinHandle<()>` | Runs `prune_once` now and then per interval until shutdown. |
