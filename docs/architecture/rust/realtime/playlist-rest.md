# playlist/rest — the REST playlist pipeline

Files: `crates/realtime/src/playlist/rest/mod.rs` (61 lines),
`crates/realtime/src/playlist/rest/auth.rs` (139 lines),
`crates/realtime/src/playlist/rest/mutation.rs`,
`crates/realtime/src/playlist/rest/persist.rs`.

Purpose: authorize a caller against the room, apply a pure reducer through the
fenced CAS write, fan out `room:snapshot`, and run the resolve follow-up. The socket commands keep
their own path (`crate::resolve::live`).

Depends on: `crate::playlist::cmd`, `crate::resolve::live`,
`crate::resolve::mint`, `crate::hub::RoomHub`, `crate::room::gate::can_mutate`,
`crate::dispatch::snapshot::build_snapshot_message`,
`bakawatch_store::Store`, `bakawatch_schema`, `bakawatch_egress`.

---

## rest/mod.rs — the error type

| Item | Shape | Notes |
| --- | --- | --- |
| `PlaylistRestError` | `enum { InvalidPayload, RoomNotFound, ItemNotFound, PreviewNotFound, PlaylistLimit, PreviewRequired, Ssrf(String), Unauthorized(&'static str), Internal }` | `#[derive(Debug)]`. The API maps these to RFC 9457 problems. `PreviewRequired`: the pasted link names a Jellyfin series/season, which imports through the preview. `Ssrf(String)` carries a public reason. |
| `From<AuthDeny>` | `AuthDeny::Internal` → `Internal`, `AuthDeny::Unauthorized(detail)` → `Unauthorized(detail)` | |
| `From<&PlaylistCmdError>` | `Limit`→`PlaylistLimit`, `Ssrf`→`Ssrf(reason)`, `NotFound`→`ItemNotFound`, `Unauthorized`→`Unauthorized("owner or moderator role required for playlist mutations")`, `OutOfRange`/`BadPayload`→`InvalidPayload`, `SelectLocked`→`Unauthorized("row clicks never switch the playing item")` | |

---

## rest/auth.rs

| Item | Shape / signature | Behaviour |
| --- | --- | --- |
| `PlaylistAccess` | `struct { caller: Caller, role: Role }` | Resolved caller plus room role. |
| `AuthDeny` | `enum { Internal, Unauthorized(&'static str) }` | Small value so handlers can answer a `Response` without tripping `result_large_err`. |
| `denied` (private) | `fn denied(detail: &'static str) -> AuthDeny` | Shortcut. |
| `authorize_playlist_mutation` | `async fn authorize_playlist_mutation<F>(store, session_actor: F, state: &RoomState, user_id: Option<&str>, user_secret: Option<&str>) -> Result<PlaylistAccess, AuthDeny>` where `F: Future<Output = Result<Option<Caller>, ()>>` | Session account wins; otherwise a non-blank `(user_id, user_secret)` pair is accepted, otherwise `Unauthorized("authentication required: ...")`. Anonymous pairs are verified against the stored identity hash (every participant here, not only the owner; `Internal` on a store failure; `Unauthorized("anonymous identity does not match this room")` on mismatch). Role: owner by id match, else the participant row, else `default_join_role`. `can_mutate(SessionKind::Room, role)` else `Unauthorized("owner or moderator role required for playlist mutations")`. |
| `load_and_authorize` | `async fn load_and_authorize<F>(store, session_actor: F, room_id, user_id, user_secret) -> Result<(RoomState, PlaylistAccess), PlaylistRestError>` | Loads the room (`RoomNotFound`/`Internal`), then authorizes. |

REST only verifies anonymous identities, never stores them; first-seen ids are
minted by `room:join`.

---

## rest/mutation.rs

### Types

| Item | Shape | Notes |
| --- | --- | --- |
| `RestMutation<'a, F>` | `struct { hub: Option<&'a RoomHub>, serve: &'a WsConfig, session_actor: F }` | Per-request wiring. `hub = None` when no sockets are served (no fan-out, no resolve queue). |
| `RestIdentity<'a>` | `struct { user_id: Option<&'a str>, user_secret: Option<&'a str> }` (`Default, Copy`) | Optional anonymous pair from the body. |
| `FollowUp` | `struct { item_id: String, url: String, name: Option<String> }` | A resolve to run after the first save (add and retry). |
| `Mutated<T>` | `struct { state: RoomState, actor: String, value: T }` | Committed mutation result. |

### Functions

| Item | Signature | Behaviour |
| --- | --- | --- |
| `head_follow_up` | `fn head_follow_up(state: &RoomState) -> Option<FollowUp>` | The head when `is_lazy_remote()`; `None` for an empty queue, a ready/failed head, or a local file waiting for its provider. |
| `mutate` | `async fn mutate<F, T>(store, mutation: RestMutation<'_, F>, room_id, identity: RestIdentity<'_>, now: i64, op: impl FnMut(&mut RoomState, &PlaylistCtx<'_>, &str) -> Result<(T, Option<FollowUp>), PlaylistCmdError>) -> Result<Mutated<T>, PlaylistRestError>` | `load_and_authorize` (authorization reads the room once), then `update_and_fanout`: `op` runs inside `room_state_update` on the record re-read under the CAS (retried on conflict), errors through `From<&PlaylistCmdError>`, and the stored snapshot is fanned out. Then `finish_resolve` when the op asked for it. |
| `import_preview` | `async fn import_preview<F>(store, mutation, room_id, identity, now, preview_id, entry_ids) -> Result<Mutated<ImportOutcome>, PlaylistRestError>` | `load_and_authorize`; `load_import_preview` (room + caller binding); `import::import_entries` inside `update_and_fanout`; resolve the head when it is lazy (`finish_resolve`); then, with a hub, enqueue every remaining `is_lazy_remote()` item on the process-wide resolve queue (`hub.resolve_queue().enqueue(ResolveJob {...})`). The queue's lease makes a later advance onto such an item race-safe. Without a hub (tests) they stay lazy. |

Note: every write here goes through `room_state_update` (SYNC-285). The load
that authorizes the caller is a snapshot; the write itself never stores a
pre-read record, so a concurrent WS or REST write is kept, not overwritten.

---

## rest/persist.rs

| Item | Signature | Behaviour |
| --- | --- | --- |
| `update_and_fanout` | `async fn update_and_fanout<T, E>(store, hub: Option<&RoomHub>, room_id, youtube_iframe_default: bool, mutate: impl FnMut(&mut RoomState) -> Result<T, E>) -> Result<(RoomState, T), RoomStateUpdateError<E>>` | `room_state_update` (fenced CAS), then `fan_out_snapshot` of the stored record when a hub exists. |
| `fan_out_snapshot` | `fn fan_out_snapshot(hub: Option<&RoomHub>, youtube_iframe_default: bool, state: &RoomState)` | Publishes `room:snapshot` to the room when a hub exists. |
| `update_error` | `fn update_error<E>(RoomStateUpdateError<E>) -> PlaylistRestError` | `NotFound` → `RoomNotFound`; every other failure → `Internal`. |
| `mutate_error` | `fn mutate_error(RoomStateUpdateError<PlaylistCmdError>) -> PlaylistRestError` | A refused op maps through `From<&PlaylistCmdError>`; a failed write through `update_error`. |
| `finish_resolve` | `async fn finish_resolve(store, hub, serve, room_id, actor_id, item_id, url, name: Option<&str>) -> Result<Option<RoomState>, PlaylistRestError>` | `Ok(None)` immediately for a blank URL (local files stay `resolving`). Otherwise: `live::run_resolver` (boxed; no room state is held), `prepare_outcome` (mint, before the write), then `update_and_fanout` applies `apply_prepared` to the record re-read under the CAS. Returns the stored room. `Internal` on a reducer refusal. |
| `load_import_preview` | `async fn load_import_preview(store, preview_id, room_id, caller_id) -> Result<PreviewRecord, PlaylistRestError>` | `store.live.preview_json(preview_id)`; absent → `PreviewNotFound`; parse failure → `Internal`; `import::authorize_import` failure → `Unauthorized("preview belongs to another room or caller")`. |
