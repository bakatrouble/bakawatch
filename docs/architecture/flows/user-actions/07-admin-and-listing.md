# User actions: listings, admin, pre-flight checks, and local UI

Scope: the My rooms dialog, the admin pages, the landing page's media
pre-flight check, the documentation routes, and the UI actions that never
reach the server (copy links, open embeds, panel/tab/sheet controls).

---

## 1. Open My rooms

**Where it starts.** `AccountControls` account dropdown → `My rooms`
(`useMyRoomsStore().show()`); the dialog is
`web/app/components/dialogs/MyRoomsDialog.vue`.

**Preconditions.** Logged-in account. Anonymous visitors never see the item.

**Frontend chain.**

1. `show()` sets `open = true` and calls `load()`.
2. `web/app/stores/my-rooms.ts` uses a Pinia Colada query (`queryKeys.myRooms`,
   `enabled: false`) whose query is `listMyRooms()`
   (`web/app/api/http/rooms.ts`).
3. `listMyRooms` is a plain `fetch('/api/me/rooms', {credentials:
   'same-origin'})` (no generated SDK operation for this route). It validates
   each row shape and caps the list at 200; `401` → `Log in to see your
   rooms.`, other failures → `Could not load rooms (HTTP n).`
4. `partitionRooms` splits rows into `Permanent Rooms` and `Temporary Rooms`,
   preserving the server's newest-first order.

**Backend chain.** `crates/api/src/routes/rooms/my_rooms.rs:list_my_rooms`: session
account required (`401 unauthenticated`), `owned_room_cards(store, uid,
MY_ROOMS_MAX)` reads the owner's registry rows and live state; each row
carries `roomId`, `displayName`, `createdAt`, `hasPassword`,
`defaultJoinRole`, `permanent`, `currentItem {name, thumbnailUrl?}`,
`viewerCount`.

**Resulting UI.** Sections with count headers, a thumbnail (or a play icon),
the display name (or slug), `Currently playing: ...` / `Nothing queued yet.`,
and the viewer count. Clicking a row navigates to `/room/:id` and closes the
dialog (`@click="close"`). Empty and error states are inline.

**Errors.** `401` (session expired) and network/server failures show the
inline message; no retry button (the dialog re-loads on each open).

---

## 2. Admin users: change a site role or disable an account

**Where it starts.** `/admin` (`web/app/pages/Admin.vue`) → `AdminUsers`
(`web/app/components/admin/AdminUsers.vue`). The route guard requires
`meta.requiresAdmin`; non-admins see `Not allowed: this page is for site
admins only.`

**Frontend chain.**

1. `useAdminUsersQuery` calls `GET /api/admin/users` with the client default
   page (`limit=50`, `offset=0`) and renders that list (username, login
   methods, role, disabled). There is no paging control in the table, so an
   installation with more than 50 accounts shows only the first page.
2. Role select (`aria-label="role for <username>"`) → `onUpdate(user,
   {siteRole})`; disabled checkbox (`aria-label="disabled for <username>"`) →
   `onUpdate(user, {disabled})` → `useUpdateUserMutation` →
   `web/app/api/http/admin.ts:updateUser` →
   `PATCH /api/admin/users/{uid}`.
3. Success invalidates the admin-users query (the table re-renders); failure
   sets the section's inline error and clears on the next attempt.

**Backend chain.** `crates/api/src/routes/admin/mod.rs:patch_user`:
`require_admin` (`401` anonymous/disabled, `403` non-admin) →
`bakawatch_auth::admin::update_user`: validate the role
(`invalid_site_role`), reject self-disable or self-demote
(`400 self_action_forbidden`), unknown uid → `404 user_not_found`; apply the
change; disabling revokes every session of the target through the
`user:{uid}:sessions` index (shared with the password-change path); each
applied change appends one SQL `audits` row.

**Resulting UI.** The table row updates. A disabled user's next request fails
as anonymous (`/api/me` → no user); their open room sockets keep their
current identity until the next join. An admin cannot lock themselves out
through this table.

**Errors.** `400 self_action_forbidden` / `invalid_site_role`, `401`, `403`,
`404 user_not_found`, `500`; messages are the client's mapped sentences.

---

## 3. Admin rooms: list and delete any room

**Where it starts.** `/admin` → `AdminRooms`
(`web/app/components/admin/AdminRooms.vue`).

**Frontend chain.**

1. `useAdminRoomsQuery` → `web/app/api/http/admin.ts:listAllRooms`, which
   pages `GET /api/admin/rooms?limit=200&offset=...` until `total` is reached.
2. Each row shows `slug (n participants)` and a `Delete` button that sets
   `pending` and opens `DeleteRoomDialog` (the same component the room
   settings use).
3. Confirm → `useDeleteRoomMutation` → `DELETE /api/rooms/{id}` with the typed
   slug → `web/app/api/http/rooms.ts:deleteRoom`. Success closes the dialog
   and invalidates the My-rooms and admin-rooms queries (the table refetches);
   failures stay inline in the dialog.

**Backend chain.** `crates/api/src/routes/admin/rooms.rs:list_rooms`
(admin-only; reads `listing::admin_rooms::list_rooms`) and the room deletion
path described in `01-room-entry.md` §11. A site admin may delete a room they
do not own; that appends one SQL `audits` row
(`room/lifecycle/delete/mod.rs:delete_audit_entry`).

**Resulting UI.** The row disappears after the refetch; members of the room
get `room:deleted` and leave. Admin deletions do not require typing their own
identity beyond the slug confirmation.

**Errors.** `401`/`403` from the listing; deletion errors map to
`Confirmation does not match the room slug.`, `Log in as a site admin to
delete rooms.`, `You are not allowed to delete rooms.`, `Room not found.`

---

## 4. Landing page: check a media URL before creating a room

**Where it starts.** `web/app/pages/Landing.vue` → `MediaTester`
(`web/app/components/playlist/MediaTester.vue`), under "Will it play?". The
`URL` / `Local file` tabs switch the panel; `Local file` is text only
("shared from inside a room").

**Frontend chain.** `onCheck` → `useCheckMediaMutation` →
`web/app/api/http/media.ts:checkMedia` → `POST /api/media/check {url}`. A
`400` is surfaced as `playable:false, reason:'invalid-url'` rather than an
error; network/other failures show `Check failed.` or the problem detail.

**Backend chain.** `crates/api/src/routes/media/check.rs:check_handler`
(10/min per IP, answered by the layer): normalize a bare host to `https://`,
then `bakawatch_media::resolve::check::check` runs the resolver with relay
minting disabled and a CORS probe. SSRF rejections are a normal
`playable:false` answer, not a 500. Success:
`{playable:true, title, playbackMode, message}`; failure:
`{playable:false, failureReason, message}`.

**Resulting UI.** `Playable: <title> (mode)` or `Not playable (<reason>)`,
plus the message. Nothing is stored; no session is required.

**Errors.** `400 invalid_url` → "Paste a valid http(s) URL."; `429` → problem
detail; `500` → `Media check failed (HTTP 500).`

---

## 5. Documentation routes

`/docs` redirects to `/docs/scalar/rest`; `/docs/scalar/{rest,ws}` and
`/docs/redoc/{rest,ws}` render the reference pages, and legacy `/docs/rest`,
`/docs/ws`, `/docs2*` redirect. These are pure navigation; the pages load the
served OpenAPI/AsyncAPI documents. The app header hides on `/docs*`
(`App.vue:isBare`).

---

## 6. Room header and sidebar: clipboard, embeds, layout

| Action | Element | Behaviour |
| --- | --- | --- |
| Copy room link | `RoomHeader.vue`, `aria-label="Copy room link"` | `navigator.clipboard.writeText(origin + /room/<slug>)`; the icon flips to a check for the copied window (`useCopiedFlag`); failure just leaves the copy icon |
| Open player embed | `EmbedsPopover.vue` `Player embed` link | new tab `/room/<id>/player` |
| Open control embed | `EmbedsPopover.vue` `Control embed` link (owner/co-host) | new tab `controlUrlFor(roomId, loggedIn)` (a hash identity is appended for anonymous owners, see `useHashIdentity`) |
| Copy control URL | `EmbedsPopover.vue` button | clipboard; inline `Copy failed.` on rejection |
| Show QR for the control URL | `EmbedsPopover.vue` | `qrcode.vue` renders the same URL as SVG |
| Toggle the sidebar | `RoomHeader.vue`, `aria-label` `Show panel` / `Hide panel` | `useRoomShell.onToggleClick`: closes a mobile sheet with its animation, else toggles collapse; focus returns to the toggle |
| Switch Playlist / Logs (and Watchers in the sheet) | `RoomSidebarTabs.vue` | local tab state; no request |
| Drag the bottom sheet / pill | `RoomSheetHandle.vue`, `RoomSheetPill.vue` → `useBottomSheet` | local pointer gesture; no request |
| Close the mobile panel | `RoomSidebarHead.vue` X, or the strip-close button | collapses the sidebar |
| Copy a playlist row's URL | `PlaylistPanel.vue`, `aria-label="Copy media URL"` | clipboard only |
| Open the original media page | playlist row URL link | `originalMediaLink(sourceUrl)` (e.g. a YouTube watch URL); new tab |

None of these mutate room state. The device-level preferences behind the
layout (mobile sheet vs side panel, ambient light, pointer activation) live in
`web/app/stores/device-prefs.ts` (localStorage) and are covered in
`04-presence-and-cursor.md` and `02-playback.md`.

---

## 7. Admin/listing error surface

| Place | Mechanism |
| --- | --- |
| My rooms | inline `error` from the query; `Try again` is "reopen the dialog" |
| Admin users | inline `updateError` (cleared on each attempt) or the query error |
| Admin rooms | inline query error; delete errors in the dialog |
| Media tester | inline `error` under the form |
| Everywhere else | `ApiError.message` or a mapped sentence |

---

## 8. Device settings dialog (local preferences)

**Where it starts.** `AccountControls`: `Preferences` (anonymous, gear icon,
`aria-label="Preferences"`) or the account dropdown `Settings` — both open
`web/app/components/dialogs/SettingsDialog.vue` (`web/app/stores/settings-dialog.ts` store).

**Nature.** Everything here is device-local: `web/app/stores/device-prefs.ts`
uses `useLocalStorage`, and nothing is sent to the server. The dialog's
description says so ("Preferences kept on this device").

**Controls and effects.**

| Control | Values | Stored key | Effect |
| --- | --- | --- | --- |
| Mobile room layout | `Bottom sheet` / `Side panel` | `bakawatch.mobileRoomLayout` | `useMobileRoomLayout`: below `lg` (and not a landscape phone) picks the sidebar container; landscape phones always use the side panel; desktop ignores it |
| Ambient light | `On` / `Off` | `bakawatch.ambientLight` | `web/app/components/room/ambient-light.ts` samples the picture and glows the page and letterbox bars |
| Shared pointer | `Share` / `Do not share` | `bakawatch.pointerSharing` | enables `cursor:point` (action 04 §2); turning it off releases an active hold |
| Activation | `Right button` / `Middle button` / `Key` | `bakawatch.pointerActivation` | which hold places the pointer |
| Key capture | `Press a key (Esc cancels)` | `bakawatch.pointerKey` | the next `KeyboardEvent.code`; Escape keeps the old one |

Player volume and mute are saved by `usePlayerVolume` under
`bakawatch.playerVolume` / `bakawatch.playerMuted`, but have no control in this
dialog (they follow the player's own volume UI).
`bakawatch.subtitlesEnabled` / `bakawatch.subtitleLanguage` are written by the
caption picks.

**Resulting UI.** Changes apply immediately in the open room (the store is
shared); closing the dialog with `Done` persists nothing further because the
writes already happened.
