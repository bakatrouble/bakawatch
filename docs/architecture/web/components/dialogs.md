# Global dialogs

Source: `web/src/components/dialogs/AccountDialog.vue`,
`web/src/components/dialogs/MyRoomsDialog.vue`,
`web/src/components/dialogs/SettingsDialog.vue`.

All three are mounted once in `App.vue` and are controlled by `v-model:open`
bound to a Pinia store ref. They are not teleported anywhere special; `UModal`
handles the overlay.

## `AccountDialog.vue`

Purpose: profile and account management — read-only username/role/login methods,
editable display name, OIDC link/unlink, add/change password, log out, delete
account (with a second confirmation modal).

Props: `open: boolean`. Emits: `update:open` with a boolean. Exposes: nothing.

Children: `UModal` (twice: account and delete confirmation), `UButton`,
`UInput`, `PasswordForm`.

Stores/composables: `useRouter`, `useSession()` → `session`, `fetchMe`;
mutations `useLogoutMutation`, `useUnlinkOidcMutation`,
`useSetDisplayNameMutation`, `useDeleteAccountMutation`; `api.auth.startOidcLink`.

### State

| Ref | Meaning |
| --- | --- |
| `error` | top-level account error line |
| `busy` | disables link/unlink/logout/delete buttons during those calls |
| `displayDraft` | display-name input |
| `displayError`, `displayDone` | display-name result lines |
| `displayBusy` | disables the display-name Save button |
| `confirmOpen` | delete-confirmation modal visibility |
| `typedName` | username typed into the confirmation |
| `deletePassword` | current password for deletion (only when the account has one) |
| `deleteError` | delete failure text |
| `deleteRooms` | owned-room ids returned by a 400 `owned_rooms` |
| `deleteBusy` | disables the confirmation buttons |

### Computed

- `isOpen` — getter `props.open`, setter emits `update:open`.
- `showPasswordForm` — `session.hasPassword || !session.loginMethods.includes('local')`.
  `PasswordForm` is hidden only for a local account that somehow reports no
  password (the comment states the form shows for password accounts and for
  OIDC-only accounts that may add one).

### Functions

- `onOpenChange(next)` — emits `update:open` (both modals route their
  `update:open` here or to `confirmOpen`).
- `close()` — emits `update:open` with `false`.
- `onLink()` — clears `error`, calls `api.auth.startOidcLink()`
  (`GET /api/auth/oidc/link`, a plain navigation that 302s to the IdP). The
  link callback answers JSON, so the user returns to the app manually.
- `onUnlink(): Promise<void>` — sets `busy`, clears `error`; picks the provider
  as the first `loginMethods` entry that is not `'local'`, defaulting to
  `'oidc'`; awaits `unlinkOidcMutation.mutateAsync(provider)`
  (`DELETE /api/auth/oidc/link?provider=...`) then `fetchMe()`. Errors set
  `error`; `busy` cleared in `finally`.
- `onLogout(): Promise<void>` — `POST /api/auth/logout`, `fetchMe()`, `close()`,
  `router.push('/')`. Errors set `error`. (No `logout` button here is disabled
  by `busy`, but the handler still sets it.)
- `onSaveDisplayName(): Promise<void>` — sets `displayBusy`, clears
  `displayError`/`displayDone`; awaits
  `displayNameMutation.mutateAsync(trimmed === '' ? null : displayDraft.value)`
  (`POST /api/account/display-name`); writes the server's value back into
  `displayDraft`, sets `displayDone` ("Display name cleared." / "Display name
  saved."), then `fetchMe()`. Failure sets `displayError`.
- `openConfirm()` — resets `deleteError`, `deleteRooms`, `typedName`,
  `deletePassword`, then `confirmOpen = true`.
- `onDelete(): Promise<void>` — sets `deleteBusy`, clears errors and rooms.
  Compares `typedName.trim().toLowerCase()` with the session username
  (case-insensitive); mismatch sets "Type your username to confirm." and stops.
  Otherwise awaits `deleteAccountMutation.mutateAsync({ ...(hasPassword ? {currentPassword: deletePassword} : {}), typedUsername })`
  (`DELETE /api/account`). On success closes both modals, `fetchMe()` then
  `router.push('/')`. On `ApiError.code === 'owned-rooms'` it reads the attached
  `rooms` array and shows "Delete or transfer your rooms first: a, b." (or the
  generic line); other errors show their message. `deleteBusy` cleared in
  `finally`.
- `watch(() => props.open)` — on each open, clears `error`, `displayError`,
  `displayDone`, then `fetchMe()` and copies `session.displayName` into
  `displayDraft`. This is why the dialog refreshes on open rather than mount.

### User actions

| Element | Action |
| --- | --- |
| Display-name form submit / Save | `onSaveDisplayName` → POST display name |
| "Link OIDC" | `onLink` → navigate to `/api/auth/oidc/link` |
| "Unlink OIDC" | `onUnlink` → DELETE oidc link, refresh session |
| "Log out" | `onLogout` → POST logout, refresh, close, go to `/` |
| "Delete account" | `openConfirm` → second modal |
| Confirmation "Cancel" | `confirmOpen = false` |
| Confirmation "Delete account" | `onDelete` → DELETE /api/account |
| `PasswordForm` `saved` | calls `fetchMe` (refreshes `hasPassword`/`loginMethods`) |
| Overlay / Escape / close on either modal | emits `update:open` false |

The main modal body prints `session.username`, `session.role`,
`session.loginMethods.join(', ') || 'none'`. The delete modal requires the
username and, for password accounts, the current password.

```mermaid
flowchart TD
    open["Dialog opened"] --> refresh["fetchMe + fill displayDraft"]
    refresh --> choose{"User action"}
    choose -->|"Save display name"| dn["POST /api/account/display-name"]
    choose -->|"Link OIDC"| link["Navigate /api/auth/oidc/link"]
    choose -->|"Unlink OIDC"| unlink["DELETE /api/auth/oidc/link"]
    choose -->|"Log out"| out["POST /api/auth/logout"]
    choose -->|"Delete account"| confirm["Confirmation modal"]
    confirm -->|"username matches"| del["DELETE /api/account"]
    del -->|"400 owned_rooms"| list["Show room ids, stay open"]
    del -->|"success"| home["fetchMe + router /"]
    out --> home
```

## `MyRoomsDialog.vue`

Purpose: list every room the logged-in account owns, split into permanent and
temporary sections, with a link into each room.

Props: `open: boolean`. Emits: `update:open`. Exposes: nothing.

Children: `UModal`, `LoadingRows`, `router-link`, `EyeIcon`, `PlayIcon`.

Store: `useMyRoomsStore()` with `storeToRefs` → `rooms`, `loading`, `error`.
The store field `open` is not read here; `App.vue` binds it.

Helpers: `partitionRooms`, `currentlyPlaying` (`utils/myRooms.ts`),
`roomTitle` (`utils/roomTitle.ts`).

Computed/state:

- `isOpen` — getter `props.open`, setter emits `update:open`.
- `RoomSection` interface: `{key, title, emptyNote, rooms}`.
- `sections` — `partitionRooms(rooms.value)` wrapped into two fixed sections:
  `Permanent Rooms` / `No permanent rooms yet.` and `Temporary Rooms` / `No
  temporary rooms yet.`. Order inside each section is the server order
  (newest first).

Functions:

- `onOpenChange(next)` — emits `update:open`.
- `close()` — emits `update:open` false. Called by each room link's `@click`, so
  following a room closes the dialog.
- `thumbnail(room)` — trimmed `room.currentItem.thumbnailUrl`, or `null` when
  blank. The template shows an `<img>` with that URL, else a play icon.

Rendering order: `LoadingRows` (label "Loading rooms", 3 rows, `h-14`) while
`loading`; the error message; "You do not own any rooms yet." when the list is
empty; otherwise a scrollable (`max-h-80`) body of sections. Each row shows the
thumbnail or icon, the title (`roomTitle(roomId, displayName)`), the room id
under a display name, "Currently playing: X" or "Nothing queued yet.", and the
viewer count with an eye icon.

No API call of its own: the GET `/api/me/rooms` is triggered by
`myRooms.show()` / `load()` in the store. Nothing is mutated.

User actions:

| Element | Action |
| --- | --- |
| Room row (`router-link` to `{name:'room', params:{id}}`) | navigate to the room, `close()` |
| Overlay / close | emits close |

## `SettingsDialog.vue`

Purpose: device-local preferences (no server field, `localStorage` only).

Props: none. Emits: none. Exposes: nothing.

Children: `UModal`, `UButton`.

Stores: `useSettingsDialogStore()` (`open`, `show`, `close`);
`useDevicePrefsStore()` with `storeToRefs` →
`mobileRoomLayout`, `ambientLight`, `pointerActivation`, `pointerKey`,
`pointerSharing`.

Computed `open` — getter reads the store, setter calls `show()`/`close()`. The
dialog is bound with `v-model:open="open"` and its own "Done" button calls
`settingsDialog.close()`.

Option tables:

- `layoutOptions`: `sheet` "Bottom sheet", `panel` "Side panel".
- `ambientOptions`: `true` "On", `false` "Off".
- `activationOptions`: `right` "Right button", `middle` "Middle button", `key`
  "Key" (`PointerActivation`).

State: `capturingKey = ref(false)`.

Functions:

- `captureKey(event: KeyboardEvent)` — `preventDefault()`, removes itself from
  `window` (`capture: true`), sets `capturingKey = false`; unless the key is
  `Escape`, stores `prefs.setPointerKey(event.code)`. It is registered only by
  `startKeyCapture`, and removed on the first key.
- `startKeyCapture()` — sets `capturingKey = true` and adds the `keydown`
  listener on `window` with capture.

Template sections, all buttons rendered with `aria-pressed` and a `subtle`
variant for the active value:

1. **Mobile room layout** — `setMobileRoomLayout(value)`; explanatory text says
   landscape phones always use the side panel.
2. **Ambient light** — `setAmbientLight(value)`.
3. **Shared pointer** — `Share` / `Do not share` → `setPointerSharing`;
   activation buttons → `setPointerActivation`; when activation is `'key'`, a
   capture button labelled `Key: <code>` (or "Press a key (Esc cancels)" while
   capturing). Text notes the pointer never seeks and that touch devices and
   the YouTube player do not share.

Notes:

- The `keydown` listener is not removed on dialog close or component unmount;
  only `captureKey` itself removes it. Since `startKeyCapture` is the only
  registration point, at most one capture listener is live and it is removed at
  the next key press. `Escape` removes it without changing the stored key.
- Every setter writes through `useLocalStorage` with `writeDefaults: false`,
  synchronous writes, no cross-tab listening, and swallowed storage errors
  (see `stores/device-prefs.ts`).
- The same store instance is used by the room page (`useMobileRoomLayout`,
  `RoomStage` ambient light), so changes apply to an open room without reload.
