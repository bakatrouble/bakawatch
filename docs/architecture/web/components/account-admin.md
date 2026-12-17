# Account controls and admin surfaces

Source: `web/app/components/account/AccountControls.vue`,
`web/app/components/admin/AdminRooms.vue`, `web/app/components/admin/AdminUsers.vue`,
`web/app/pages/Admin.vue`.

## `AccountControls.vue`

Purpose: the account area of the app header (and of the room header). Logged in
it is one dropdown button labelled with the display name (falling back to the
username); anonymous it is "Log in", "Register" and a Preferences gear.

Props: none. Emits: none. Exposes: nothing.

Children: `Button`, `DropdownMenu`, `Skeleton`, `UserIcon`,
`SettingsIcon` (`@lucide/vue`).

Stores/composables:

- `useSession()` → `session`, `known`, `fetchMe`, `ensureKnown`.
- `useAuthModalStore()`, `useAccountDialogStore()`, `useMyRoomsStore()`,
  `useSettingsDialogStore()`.
- `useLogoutMutation()` (`POST /api/auth/logout`, invalidates `['me']`).
- `useRouter()` for the post-logout navigation.

State (computed):

- `isLoggedIn = session.value.status === 'logged-in'`.
- `accountLabel` = trimmed `displayName` when non-empty, else `username`, else
  `''`.
- `accountItems` — the dropdown groups:
  - group 1: `Profile` → `accountDialog.show()`.
  - group 2: `My rooms` → `myRooms.show()` (opens the dialog and triggers the
    GET `/api/me/rooms` fetch); `Settings` → `settingsDialog.show()`.
  - group 3: `Log out` → `onLogout()`.

Functions:

- `onLogout(): Promise<void>` — awaits `logoutMutation.mutateAsync()`
  (`POST /api/auth/logout`), then refreshes the session through
  `refreshSessionAfterAction(fetchMe)` (`GET /api/me`), then closes and
  `router.push('/')`. A rejected logout leaves the menu open and the user
  logged in from the UI's point of view. A failed refresh after a logout that
  succeeded does not show an error: it is logged with `console.error` and the
  logout still completes.
- `onMounted(() => void ensureKnown())` — loads the session once for pages that
  never ask for it. `ensureKnown` shares one in-flight `fetchMe` between
  callers.

Template and user actions:

| Element | Condition | Action |
| --- | --- | --- |
| `Skeleton` (h-7, w-24) | `!known` | none; `aria-hidden` |
| Account dropdown button (user icon + truncated label) | `known && isLoggedIn` | opens the menu; menu items act as above |
| "Log in" ghost button | `known && !isLoggedIn` | `authModal.openLogin()` (opens `AuthModal` in login mode) |
| "Register" outline button | same | `authModal.openRegister()` |
| Gear icon button (`aria-label="Preferences"`) | same | `settingsDialog.show()` |

Network caused: `GET /api/me` on mount (once per app load, shared), and on
logout. No WebSocket traffic.

## `AdminUsers.vue`

Purpose: the site-admin users table with a role select and a disabled checkbox
per row.

Props: none. Emits: none. Exposes: nothing.

Children: `Select`, `Checkbox`. No child components of this app.

Data:

- `useAdminUsersQuery()` → `GET /api/admin/users?limit=50&offset=0`,
  cache key `['admin','users']`.
- `useUpdateUserMutation()` → `PATCH /api/admin/users/{uid}`, invalidates
  `['admin','users']` on success.

Computed/state:

- `users` = query data or `[]`.
- `updateError = ref('')` — mutation error text, cleared on each attempt.
- `error` — `updateError` when set, else the query error's message, else `''`.
  A load error therefore does not hide an update error.
- `busyUid = ref('')` — the uid whose controls are disabled while its PATCH runs.

Functions:

- `onUpdate(user, patch): Promise<void>` — sets `busyUid`, clears
  `updateError`, awaits `updateUserMutation.mutateAsync({ uid, patch })`
  (`PATCH /api/admin/users/{uid}` with `{siteRole?} or {disabled?}`), stores the
  error message on failure, clears `busyUid` in `finally`. The success answer is
  not merged locally; the invalidated query refetches the table.
- `onRoleSelect(user, value: unknown)` — accepts only `'user'`/`'admin'` and
  calls `onUpdate(user, { siteRole: value })`. Other values are ignored.

User actions:

| Element | Action |
| --- | --- |
| Role `Select` per row | `onRoleSelect` → PATCH siteRole |
| Disabled `Checkbox` per row | `onUpdate(user, { disabled: $event === true })` → PATCH disabled |
| — | Both controls are disabled while `busyUid === user.uid` |

Error text comes from `api/http/admin.ts`: 401 "Log in as a site admin first.",
403 "Admin only.", 404 "User not found.", plus the mapped 400 reasons
(`self-action-forbidden`, `invalid-role`). The table prints `user.loginMethods.join(', ')`.

## `AdminRooms.vue`

Purpose: the site-admin list of every room with a slug-confirmed delete.

Props: none. Emits: none. Exposes: nothing.

Children: `Button`, `DeleteRoomDialog`.

Data:

- `useAdminRoomsQuery()` → `listAllRooms()`: `GET /api/admin/rooms?limit=200&offset=N`
  in a loop until `total` is reached (the wrapper pages internally; see
  [../logic/api.md](../logic/api.md)).
- `useDeleteRoomMutation()` → `DELETE /api/rooms/{id}` with body
  `{confirm: "<slug>"}`; on success invalidates `['me','rooms']` and
  `['admin','rooms']`.

State:

- `rooms` = query data or `[]`.
- `error` = query error message or `''` (load errors only).
- `pending = ref<AdminRoomRow | null>(null)` — the row whose delete dialog is
  open; the dialog is rendered only while non-null.
- `busy = ref(false)`, `deleteError = ref('')` — passed to the dialog.

Functions:

- `onConfirmDelete(typed: string): Promise<void>` — returns when no `pending`.
  Sets `busy`, clears `deleteError`, awaits
  `deleteRoomMutation.mutateAsync({ id: pending.id, confirm: typed })`. On
  success clears `pending` (dialog closes; the invalidated table refetches). On
  failure maps `ApiError.code`: `confirm-mismatch` → "Confirmation does not
  match the room slug.", `not-logged-in` → "Log in as a site admin to delete
  rooms.", `not-allowed` → "You are not allowed to delete rooms.",
  `not-found` → "Room not found. It may already have been deleted.", otherwise
  the error message. `busy` is cleared in `finally`. The dialog stays open on
  failure.
- `onCloseDialog()` — clears `pending` and `deleteError`.

User actions:

| Element | Action |
| --- | --- |
| "Delete" button per row (`color="error"`) | `pending = room` → opens `DeleteRoomDialog` |
| Dialog Cancel / overlay close | `onCloseDialog` |
| Dialog confirm | `onConfirmDelete(typed)` as above |

The row prints `room.slug (N participants)`. The list shows "No rooms." when
empty. There is no pagination control: the wrapper loads every page.

## `pages/Admin.vue`

Purpose: the `/admin` page; renders the two admin sections for site admins and a
refusal message for everyone else.

Props/emits/exposes: none (route page).

Children: `AdminUsers`, `AdminRooms`, `LoadingRows`.

Store: `useSession()` → `session`, `fetchMe`.

State: `checked = ref(false)` — becomes true once the session refresh settles.

Functions: `onMounted` calls `fetchMe().finally(() => checked = true)`. A failed
`fetchMe` still sets `checked` (the `.finally`), so the page shows the refusal
rather than a permanent skeleton.

Template branches:

1. `checked && session.role === 'admin'` → `AdminUsers` then `AdminRooms`.
2. `checked` otherwise → "Not allowed: this page is for site admins only."
3. not checked → `LoadingRows label="Loading admin" :rows="4" row-class="h-10"`.

Note: the router guard already redirects non-admins to `/`; this page's own
check covers a role change after navigation and a direct render.
