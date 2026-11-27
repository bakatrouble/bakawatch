# Room creation and mutations

`POST /api/rooms` (creation, below), `DELETE /api/rooms/{id}`,
`PATCH /api/rooms/{id}/settings`, `PUT /api/rooms/{id}/participants/{userId}/role`,
`POST /api/rooms/{id}/participants/{userId}/kick`.

## POST /api/rooms

Creation is a REST action. `room:join` only joins an existing room: a join naming a
missing slug is refused with `room_not_found` and creates nothing, so a reconnect
after a delete never recreates the room.

- **Auth**: the session account when present; otherwise the anonymous pair in the body.
  A session makes `identity` unused.
- **Request**: `CreateRoomRequest {roomId?: string, identity?: {userId?, userSecret?}}`.
  `roomId` asks for a custom slug (account callers only); absent or blank takes a random
  slug. Anonymous callers take a random slug only while `ALLOW_ANONYMOUS=true`.
- **Response**: `201` with `CreateRoomResponse {roomId}`, the claimed slug. The client joins
  it over the socket next.
- **Problems**: `400 slug_invalid` (custom slug fails `normalize_custom_slug`),
  `401 unauthenticated` (no session and no anonymous pair), `403 create_forbidden`
  (anonymous creation disabled), `403 custom_slug_requires_login` (anonymous custom slug),
  `409 slug_taken` (already claimed, or a lost claim race), `429` (over the per-IP limit),
  `500 internal_error`.
- **Rate limit**: `room_create_limit`, 120/min per client IP, burst 60
  (`crates/ratelimit/src/http.rs`). Not counted in `/api/health`.

Handler chain (`crates/api/src/routes/rooms/create.rs:create_room_handler`):

1. The session caller (`bakawatch_auth::caller::session_caller`), else
   `anonymous_caller(identity.userId, identity.userSecret)`; neither is `401`.
2. `bakawatch_realtime::room::lifecycle::admission::create_room` (realtime owns the rules):
   - `decide(caller, roomId, config)` → `SlugMode::Random`, `SlugMode::Custom`, or a
     `RejectReason` (`create_forbidden`, `custom_slug_requires_login`, `slug_invalid`).
   - Custom: a live record already present → `slug_taken`; otherwise
     `slugs::claim_custom_slug` claims atomically. Random: `slugs::claim_random_slug`.
     The claim writes the SQL registry row first (My Rooms and the sweeper see it), then the
     live record and the index entry.
   - `finish_claim`: the winner is read back; an anonymous owner gets
     `identity::store_identity` (the argon2id hash of the secret, so the owner's first join
     verifies it; a refused slug never gets an identity row).
   - Any failure after the claim releases it (`LiveRoomsRepo::release_claim`): the identity
     hash, the live record and the index entry go, then the registry row last, so the slug is
     free for a retry. A release that fails partway keeps the slug claimed.
3. Success `201`; a store failure at any step is `500 internal_error`, with the slug released.

All four are inside the session layer, share `RoomsState { store, hub: Option<RoomHub> }`,
and identify the caller the same way: the session account when present, otherwise the
browser-kept anonymous pair from the body, verified against the argon2id hash at
`room:{id}:identity` (`crates/realtime/src/identity::stored_identity_matches`). `hub` is
always `Some` in production (`with_hub` in `crates/api/src/app.rs`); tests may run without it
and then no socket is notified.

None of the four has a rate-limit layer. All four read the room with
`store.live.get_state` — the durable SQL half merged with the ephemeral `room:{id}:state`
Valkey half — and write with the fenced CAS write, which writes whichever half changed
(fenced by a CAS on each side), bumps the stored revision, and publishes the merged record
on the Valkey channel `room:{id}:state` (the room-cache invalidation feed, not the socket
fan-out).

Room roles: `owner` is decided by `owner_id` (plus the secret check for anonymous owners);
otherwise the caller's participant row holds `moderator` or `guest`; an outsider reads as the
room's `defaultJoinRole`.

---

## DELETE /api/rooms/{id}

- **Auth**: the room owner (session account, or anonymous owner pair) or a site admin.
- **Request**: `DeleteRequest {confirm: string, identity: {userId?, userSecret?}}`; `confirm`
  must equal the room slug exactly.
- **Responses**: `204` with no body. Problems: `400 confirm_mismatch`, `403 forbidden`,
  `404 room_not_found`, `500 internal_error`.
- Order of checks: the room is loaded first (so an unknown room is `404`), then auth
  (`403`), then `confirm` (`400`). A non-owner therefore always sees `403`, whatever the
  confirm value.

Handler chain:

1. `crates/api/src/routes/rooms/mod.rs:delete_room_handler` builds a lazy
   `session_actor` closure (`caller::session_account` → `caller::account_caller`) and the
   anonymous pair from the body, then calls `request_delete`.
2. `crates/realtime/src/room/lifecycle/delete/request.rs:request_delete`:
   - `store.live.get_state`; `None` → `NotFound`, error → `Internal`;
   - await `session_actor`; a session `Caller` wins; otherwise a non-blank pair becomes
     `Caller::Anonymous`, else `Forbidden`;
   - `check_owner`: id match, and for an anonymous caller `store.live.identity_hash` plus
     argon2id verify;
   - `!owner && !is_site_admin(actor)` → `Forbidden`;
   - `confirm_matches` (`state.room_id == confirm`) → else `ConfirmMismatch`;
   - `delete_room`.
3. `request.rs` then publishes `room:deleted` to the room (`FanoutEvent::room`) and calls
   `hub.registry().remove_room(room_id)`.
4. `crates/realtime/src/room/lifecycle/delete/mod.rs:delete_room` → `remove_room_data`:
   - delete `room:{id}:state`, `room:{id}:identity`;
   - for every id in `store.live.take_room_media` delete `media:local:{id}` and its block
     cache (`media:local:blocks:{id}`); for every id in `store.live.take_room_previews`
     delete `playlist:preview:{id}`;
   - `store.media.viewer_delete_room(room_id)` — the viewer capability index;
   - `store.live.remove_from_index(room_id, owner_uid)` (the `user:{uid}:rooms` member only
     for `OwnerKind::User`) and `remove_from_pending`;
   - `store.rooms.remove_room(room_id)` (SQL registry row);
   - an admin deleting someone else's room appends one `room.delete` entry through
     `store.audit.append_audit` (SQL).

Store: room state read, identity hash read, many key deletes, SQL registry delete, optional
SQL audit write. WS fan-out: `room:deleted` (room-scoped). The transport treats
`room:deleted` as a close signal for member sockets; `registry.remove_room` drops the
membership entry. No background work.

Web: `web/src/api/http/rooms.ts:deleteRoom` (attaches the anonymous pair when present) →
`useDeleteRoomMutation` (invalidates `['me','rooms']` and `['admin','rooms']`).
UI: `web/src/components/room/DeleteRoomDialog.vue` via `web/src/composables/useRoomDelete.ts`
from `web/src/pages/Room.vue`, and the same dialog from `AdminRooms.vue` for site admins.

```mermaid
sequenceDiagram
  autonumber
  participant D as DeleteRoomDialog
  participant A as API delete_room_handler
  participant R as request_delete
  participant DB as room store
  participant H as Hub
  D->>A: DELETE /api/rooms/id confirm identity
  A->>R: request_delete
  R->>DB: get_state
  R->>DB: identity_hash for anonymous callers
  alt not owner and not admin
    R-->>A: Forbidden
    A-->>D: 403 forbidden
  else confirm wrong
    R-->>A: ConfirmMismatch
    A-->>D: 400 confirm_mismatch
  else owner or admin
    R->>DB: delete keys and registry row
    R->>H: publish room:deleted and remove_room
    A-->>D: 204
  end
```

---

## PATCH /api/rooms/{id}/settings

One REST call for every room setting; replaces the removed WS setting messages.

- **Auth**: field dependent (below). Missing identity → `403 forbidden`.
- **Request**: `RoomSettingsPatch` — every field optional, absent means unchanged, `{}`
  changes nothing. Tri-state fields (`joinPassword`, `youtubeIframe`, `displayName`) clear on
  explicit `null`; `defaultRole` rejects explicit `null` and `owner`. Fields:
  `joinPassword`, `defaultRole` (`moderator`|`guest`), `youtubeIframe` (bool|null),
  `displayName` (string|null, max 64 chars, no control characters), `slug` (new custom
  slug), `sponsorBlock` (`{enabled?, categories?: {category: mode}}`), `identity`
  (`{userId?, userSecret?}`).
- **Responses**: `200 RoomSnapshotPayload` (the new `roomId` after a rename, the new
  `admissionVersion` inside `roomSecurity`). Problems: `400 invalid_payload`, `400
  slug_invalid`, `403 unauthorized` (a field needs a role the caller lacks, or an anonymous
  pair that does not verify), `403 forbidden` (no identity), `404 room_not_found`, `409
  slug_taken`, `500 internal_error`.

Authorization (`crates/realtime/src/room/settings/validate.rs:authorize_and_validate`),
evaluated for every requested field before anything is written:

| Field | Allowed |
|-------|---------|
| `joinPassword` | owner only |
| `defaultRole` | owner only |
| `youtubeIframe` | owner, or site admin in any room |
| `displayName` | owner or moderator |
| `sponsorBlock` | owner only |
| `slug` | owner, signed-in account (`Caller::Account`), room owned by a user |

Value checks: an empty join password is `invalid_payload`; `defaultRole: null` and
`defaultRole: "owner"` are `invalid_payload`; an unknown SponsorBlock category is
`invalid_payload`; a blank slug is `invalid_payload`; a slug that fails
`normalize_custom_slug` is `slug_invalid`.

Handler chain:

1. `crates/api/src/routes/rooms/settings.rs:patch_room_settings` reads the body as `Bytes`
   (whitespace-only or empty → default patch; invalid JSON → `invalid_payload`), builds the
   lazy session actor and anonymous pair, and calls `patch_settings` through
   `into_settings_patch` (`settings_patch.rs`).
2. `crates/realtime/src/room/settings/mod.rs:patch_settings`:
   - `store.live.get_state` → `RoomNotFound` / `Internal`;
   - resolve the actor; an anonymous pair is verified against the identity hash
     (`Unauthorized` on mismatch);
   - `check_owner`, `is_site_admin`;
   - `authorize_and_validate` (table above);
   - `hash_join_change` (argon2id off-thread, before the write), then
     `apply_patch_with` inside the fenced `room_state_update`: join-password apply or
     clear, `set_default_role`, `set_youtube_iframe`, `set_display_name`, `set_sponsor_block`.
3. Without a slug change: the fenced CAS write, then
   `hub.changes::publish_room_changed` — `room:snapshot` plus `room:admission:changed`, both
   room-scoped.
4. With a slug change: fenced CAS write, then `store.rooms.rename_room(old, new, now)`:
   - `Renamed(state)`: publish `room:renamed {oldRoomId, nextRoomId}` on the **old** slug's
     channel, then `publish_room_changed` on the **new** slug, then
     `hub.room_cache().evict(old)`;
   - `Taken` → restore the original record and `409 slug_taken`;
   - `NotFound` → restore and `404 room_not_found`;
   - error → restore and `500 internal_error`.

Store: room state read/write; identity hash read; SQL rename (one transaction: new slug,
`permanent: true`, moved durable record, then the live key families relocated); room-cache
eviction. WS fan-out: `room:snapshot`, `room:admission:changed`, and `room:renamed` for a
rename. No background work.

Web: `web/src/api/http/rooms.ts:patchRoomSettings` →
`web/src/composables/useRoomSecurity.ts:sendPatch` (one field per user action; merges the
answer and navigates to the new id on a rename) → UI:
`web/src/components/room/RoomSettings.vue` (password, display name, slug, default role,
YouTube IFrame tri-state) and `RoomSponsorBlockSettings.vue` (SponsorBlock).

```mermaid
sequenceDiagram
  autonumber
  participant S as RoomSettings
  participant A as API patch_room_settings
  participant P as patch_settings
  participant DB as room store
  participant H as Hub
  S->>A: PATCH /api/rooms/id settings
  A->>P: patch_settings
  P->>DB: get_state
  P->>P: resolve actor and authorize each field
  P->>P: apply patch to a copy
  alt slug change
    P->>DB: CAS write then rename_room
    P->>H: room:renamed on old id
    P->>H: room:snapshot plus admission on new id
  else other fields
    P->>DB: CAS write
    P->>H: room:snapshot plus admission
  end
  A-->>S: 200 RoomSnapshotPayload
```

---

## PUT /api/rooms/{id}/participants/{userId}/role

- **Auth**: room owner only (session account or anonymous owner pair).
- **Request**: `ParticipantRoleRequest {role: "moderator"|"guest", identity: {userId?,
  userSecret?}}`. `owner` is rejected.
- **Responses**: `200 RoomSnapshotPayload`. Problems: `400 invalid_payload` (bad JSON,
  `owner` as the new role, blank target), `400 cannot_change_owner`, `403 forbidden` (no
  identity), `403 unauthorized` (pair mismatch or not the owner), `404 room_not_found`,
  `404 target_not_in_room`, `500 internal_error`.

Handler chain: `crates/api/src/routes/rooms/role.rs:update_participant_role` →
`crates/realtime/src/room/participant_role.rs:set_role`:

1. `store.live.get_state`; `resolve_actor` (shared with kick, verifies the anonymous pair);
2. `check_owner`; not owner → `Unauthorized`;
3. `role == Owner` → `InvalidPayload`; blank target → `InvalidPayload`;
4. `set_participant_role` (`crates/schema/src/room/rules/security.rs`): unknown participant →
   `TargetNotInRoom`, target is the persisted owner → `CannotChangeOwner`;
5. append one `participant.role` action-log entry (`{targetId, role}`), bounded by
   `ROOM_ACTION_LOG_LIMIT`;
6. the fenced CAS write;
7. fan out `room:snapshot` + `room:admission:changed` (room-scoped) and a **targeted**
   `session:capabilities` to the target user's sockets (`FanoutEvent::room_target`), so the
   target's client and the server-side gate see the new role.

Store: room state read/write (role + action log). No background work.
Web: `updateParticipantRole` → `useParticipantModeration.setRole` →
`web/src/components/room/RoomPresence.vue` moderator toggle → `RoomSidebarBody.vue`.

---

## POST /api/rooms/{id}/participants/{userId}/kick

- **Auth**: room owner (any participant but themself), or a moderator (guests only).
- **Request**: `ParticipantKickRequest {identity: {userId?, userSecret?}}`; the body may be
  empty (`{}` or absent) for a logged-in caller. Invalid JSON → `400 invalid_payload`.
- **Responses**: `200 RoomSnapshotPayload`. Problems: `400 invalid_payload`, `400
  cannot_kick_self`, `403 forbidden`, `403 unauthorized`, `404 room_not_found`, `404
  target_not_in_room`, `500 internal_error`.

Handler chain: `crates/api/src/routes/rooms/kick.rs:kick_participant` →
`crates/realtime/src/room/participant_kick.rs:apply_kick`:

1. `store.live.get_state`; `resolve_actor`; `check_owner`;
2. the actor must be owner, or hold role `moderator`, else `Unauthorized`;
3. blank target → `TargetNotInRoom`; target == actor → `CannotKickSelf`; target must have a
   participant row, else `TargetNotInRoom`;
4. `may_kick`: owner may remove anyone; a moderator may remove guests only;
5. `remove_participant` (also drops the target's playback pointer and stamps
   `empty_since` when the room becomes empty) and appends `participant.kick`
   (`{targetId, role}` = the removed role);
6. the fenced CAS write;
7. fan out, in this order: **targeted** `room:kicked` to the target user
   (`room_target`), then `room:snapshot` + `room:admission:changed` to the room, then
   `presence:batch`. The targeted notice goes first so the transport drops the room from the
   target's socket before the room-wide events.

Store: room state read/write. No background work. A kicked user may rejoin immediately;
nothing is blocked.
Web: `kickParticipant` → `useParticipantModeration.kick` → `RoomPresence.vue` remove
button.

```mermaid
sequenceDiagram
  autonumber
  participant V as RoomPresence
  participant A as API kick_participant
  participant K as apply_kick
  participant DB as room store
  participant H as Hub
  V->>A: POST kick userId identity
  A->>K: apply_kick
  K->>DB: get_state
  K->>K: resolve actor and check owner or moderator
  K->>DB: CAS write without target
  K->>H: room_target room:kicked
  K->>H: room:snapshot plus admission
  K->>H: presence:batch
  A-->>V: 200 RoomSnapshotPayload
```
