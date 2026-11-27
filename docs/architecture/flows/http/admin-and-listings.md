# Admin routes and room listings

`GET /api/admin/users`, `PATCH /api/admin/users/{uid}`, `GET /api/admin/rooms`,
`GET /api/me/rooms`.

The three admin routes share `AdminState { store }` and the same gate:

```rust
// crates/api/src/routes/admin/mod.rs
require_admin(store, session) -> Result<String, Box<Response>>
```

`require_admin` calls `bakawatch_auth::admin::admin_actor` (`crates/auth/src/admin/mod.rs`):
it reads the session `uid`, loads the row through `store.admin.find_by_uid` (SQL), treats a
missing or disabled row as anonymous, and returns the uid only when `site_role == "admin"`.
Refusals: no session or disabled account → `401 unauthenticated`; a live non-admin account →
`403 forbidden` ("admin role required"); backend failure → `500 internal_error`.

All three are inside the session layer and carry no rate-limit layer.

---

## GET /api/admin/users

- **Auth**: session, site admin.
- **Query**: `ListQuery {limit = 50, offset = 0}`; `limit` is clamped to
  `ADMIN_LIST_MAX_LIMIT` = 200 (`crates/schema/src/http/admin.rs`).
- **Response**: `200` with a JSON array of `AdminUserRow {id, username, siteRole, disabled,
  loginMethods, identities, createdAt}`. `identities` lists each linked OIDC identity
  as `{provider, linkedAt}`, `linkedAt` being the link instant from `identities.created_at`
  (RFC 3339), oldest first. Problems: `401 unauthenticated`, `403 forbidden`, `500
  internal_error`.
- Handler chain: `crates/api/src/routes/admin/mod.rs:list_users` → `require_admin` →
  `bakawatch_auth::admin::list_users`:
  1. `store.admin.list_accounts()` (SQL) sorted by lowercase username then uid;
  2. slice `offset..offset+limit` in memory (offset past the end gives an empty array, limit
     past the end is clamped);
  3. per row `user_view`: `store.admin.load_identities(uid)` (SQL) and
     `caller::login_methods` (`local` when `has_password`, `oidc` when the list contains
     `oidc`).
- Store: SQL account rows and identity links (read only). No fan-out.
- Web: `web/src/api/http/admin.ts:listUsers` (generated `listUsers`, defaults 50/0) →
  `useAdminUsersQuery` (key `['admin','users']`) → `web/src/components/admin/AdminUsers.vue`
  → `web/src/pages/Admin.vue`.

---

## PATCH /api/admin/users/{uid}

Set the site role and/or the disabled flag.

- **Auth**: session, site admin.
- **Request**: `PatchUser {siteRole?: "user"|"admin", disabled?: boolean}`; every field is
  optional and `{}` is a no-op that returns the current row.
- **Response**: `200 AdminUserRow`. Problems: `400 invalid_site_role`, `400
  self_action_forbidden`, `401 unauthenticated`, `403 forbidden`, `404 user_not_found`,
  `500 internal_error`.
- Handler chain: `crates/api/src/routes/admin/mod.rs:patch_user` → `require_admin` →
  `bakawatch_auth::admin::update_user(store, actor, uid, change)`:
  1. `validate_role_change`: role must be absent, `user`, or `admin`.
  2. `load_account` → `store.admin.find_by_uid`; missing → `NotFound`.
  3. `is_self_action`: blocking when the target is the actor and the change demotes to
     `user` or disables.
  4. `apply_site_role` (only when it differs): `store.admin.set_site_role`, then one audit
     entry `admin.set_role` (`store.admin.append_audit`, SQL) and an info log with redacted
     ids.
  5. `apply_disabled` (only when it differs): `store.admin.set_disabled`, audit entry
     `admin.disable` or `admin.enable`; when disabling,
     `revoke_all_sessions` → `store.admin.revoke_sessions_fast(uid)` (one Valkey step that
     removes the session records and the index).
  6. `reload_account` and `user_view` (identities read).
- Store: SQL `set_site_role` / `set_disabled` / `append_audit`; Valkey session records and
  `user:{uid}:sessions` on disable; SQL identities read. No WS fan-out: sockets of a
  disabled user are not closed by this route (they resolve to anonymous on their next
  `room:join`).
- Web: `web/src/api/http/admin.ts:updateUser` → `useUpdateUserMutation` →
  `AdminUsers.vue` role select and disabled checkbox. The mutation invalidates
  `['admin','users']`. `400 self_action_forbidden` and `400 invalid_site_role` have
  dedicated messages.

```mermaid
sequenceDiagram
  autonumber
  participant U as AdminUsers
  participant A as API patch_user
  participant C as auth update_user
  participant DB as SQL accounts
  participant V as Valkey sessions
  U->>A: PATCH /api/admin/users uid
  A->>A: require_admin
  A->>C: update_user actor uid change
  C->>DB: find_by_uid
  alt self demote or disable
    C-->>A: SelfAction
    A-->>U: 400 self_action_forbidden
  else allowed
    C->>DB: set_site_role or set_disabled
    C->>DB: append_audit
    opt disabling
      C->>V: revoke_sessions_fast
    end
    C-->>A: UserView
    A-->>U: 200 AdminUserRow
  end
```

---

## GET /api/admin/rooms

- **Auth**: session, site admin.
- **Query**: `ListQuery {limit = 50, offset = 0}`, `limit` clamped to 200.
- **Response**: `200 {rooms: AdminRoomRow[], total}` where each row is `{id, slug,
  ownerId, ownerKind, participantCount, createdAt}`; `slug` and `id` both carry the room id.
  Problems: `401`, `403`, `500 internal_error` (a store read failure or unreadable rows).
- Handler chain: `crates/api/src/routes/admin/rooms.rs:list_rooms` → `require_admin` →
  `bakawatch_realtime::listing::admin_rooms::list_rooms`
  (`crates/realtime/src/listing/admin_rooms.rs`):
  1. `store.admin.list_room_states()` — every durable room row merged with its live half;
  2. sort by `room_id`, `total` = count, slice by offset/limit;
  3. each row: id, owner id/kind, `participantCount` = live `participants.len()`,
     `createdAt` = the room's `created_at` column (an RFC 3339 instant, the creation time), and
     `updatedAt` = the room's `updated_at` (an RFC 3339 instant, the last durable write).
- Rows that do not decode (a bad enum text, a negative count) are skipped with a
  warning, as in the sweep; a missing live state reads as the empty live half
  (`load_states`, `crates/store/src/repos/room_record.rs`). A store error fails the page
  with `500`.
- Store: SQL room rows + Valkey live halves (read only). No fan-out.
- Web: `web/src/api/http/admin.ts:listAllRooms` pages with `limit = 200` until `total`,
  `useAdminRoomsQuery` (key `['admin','rooms']`) → `AdminRooms.vue` → `Admin.vue`.

---

## GET /api/me/rooms

- **Auth**: session; no live account → `401 unauthenticated`.
- **Response**: `200 {rooms: MyRoomRow[]}`. Row fields (camelCase):
  `roomId`, `displayName` (omitted when unset, because the struct uses
  `skip_serializing_if = "Option::is_none"`), `createdAt` (= `owner_updated_at`, an RFC 3339
  instant), `hasPassword`, `permanent`, `defaultJoinRole`, `currentItem` (`null`, or
  `{name, thumbnailUrl}`), `viewerCount`. Problems: `401 unauthenticated`, `500
  internal_error`.
- Handler chain: `crates/api/src/routes/rooms/my_rooms.rs:list_my_rooms`:
  1. `caller::session_account` (SQL account read);
  2. `bakawatch_realtime::listing::owned_rooms::owned_room_cards(store, uid, 200)`;
  3. map `RoomCard` → `MyRoomRow`.
- `owned_room_cards` (`crates/realtime/src/listing/owned_rooms.rs`):
  1. `store.rooms.list_owned_rooms(uid)` — durable rows for that owner, batched and merged
     with their live halves and resolved items in one pass;
  2. keep rows with `owner_kind == User` and `owner_id == uid`;
  3. re-read the live state with `store.rooms.live_room_state` (falls back to the durable
     record when the read fails);
  4. build the card: display name from the live state, `hasPassword` from
     `join_password_hash.is_some()`, `permanent` from
     `bakawatch_store::repos::rooms::is_permanent` (a custom slug is permanent), `defaultJoinRole`
     as its wire string (`guest` on any serialization failure), `currentItem` = playlist
     head with the name falling back to `source_url` and `thumbnailUrl` from the item's
     `thumbnail_url` field, `viewerCount` = `participants.len()`;
  5. sort by `created_at` descending, then room id, and truncate to `MY_ROOMS_MAX` (200).
- Store: SQL room rows plus Valkey live halves (read only). No fan-out.
- Web: `web/src/api/http/rooms.ts:listMyRooms` uses a plain `fetch('/api/me/rooms')`
  (comment: "the generated client has no operation for this route yet"; the generated
  `listMyRooms` does exist in `web/src/api/generated/sdk.gen.ts`). The rows are validated
  by `isMyRoomRow`/`isMyRoomCurrentItem` and capped at 200.
  Consumer: `web/src/stores/my-rooms.ts` (Pinia Colada key `['me','rooms']`, lazy
  `enabled: false`, loaded by `show()`) → `web/src/components/dialogs/MyRoomsDialog.vue`,
  opened from the header / `web/src/App.vue`.

```mermaid
sequenceDiagram
  autonumber
  participant M as MyRoomsDialog
  participant S as my-rooms store
  participant A as API list_my_rooms
  participant L as owned_room_cards
  participant DB as SQL rooms
  participant V as Valkey live state
  M->>S: show
  S->>A: GET /api/me/rooms
  A->>A: session_account
  A->>L: owned_room_cards uid 200
  L->>DB: list_owned_rooms
  loop each owned room
    L->>V: live_room_state
  end
  L-->>A: cards sorted newest first
  A-->>S: rooms
  S-->>M: rooms plus loading and error
```
