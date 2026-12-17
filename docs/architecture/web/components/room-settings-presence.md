# Room settings, SponsorBlock and viewer list

Source: `web/app/components/room/RoomSettingsDialog.vue`,
`RoomSettings.vue`, `RoomSponsorBlockSettings.vue`, `RoomPresence.vue`,
`RoomPresenceRow.vue`, `presence-view.ts`.

The settings form is a thin view over a `RoomSecurityController`
(`useRoomSecurity`), passed down from the room page. The viewer list renders the
store's `presenceUsers` and calls the moderation REST endpoints through
`useParticipantModeration`.

## Settings data flow

```mermaid
flowchart LR
    page["Room.vue"] -->|"controller"| dlg["RoomSettingsDialog"]
    dlg --> form["RoomSettings"]
    form --> sponsor["RoomSponsorBlockSettings"]
    form -->|"setPassword / setDefaultRole / setYoutubeIframe / setDisplayName / setSlug"| ctrl["useRoomSecurity"]
    sponsor -->|"setSponsorBlock"| ctrl
    ctrl -->|"PATCH /api/rooms/:id/settings"| rest["REST"]
    rest -->|"answer merged locally"| ctrl
    rest -.->|"room:snapshot / room:admission:changed"| ctrl
```

Every setting is a PATCH with only the changed field; the controller merges the
PATCH answer and later fan-out frames. `settingsPending` blocks a second PATCH
while one is in flight, and `settingsError` collects the rejection text.

## `RoomSettingsDialog.vue`

Purpose: modal wrapper for `RoomSettings` plus the Danger zone (delete).

Props: `controller: RoomSecurityController`, `open: boolean`,
`isOwner?: boolean`, `signedIn?: boolean`, `canDelete?: boolean`.
Emits: `close`, `delete-click`. Exposes: nothing.

Children: `Dialog`, `Button` (`Trash2Icon`), `RoomSettings`.

Functions:

- `onOpenChange(open)` — on close emits `close`.
- `onDelete()` — emits `close` then `delete-click` (the delete confirmation is a
  separate dialog; closing settings first avoids stacked modals).

Template: `Dialog` (`title="Room settings"`, description lists name, slug, join
password, default join role, YouTube player and SponsorBlock; content
`max-h-[80vh] overflow-y-auto sm:max-w-lg`) → `RoomSettings` with
`isOwner ?? true` and `signedIn ?? false`. When `canDelete`, a "Danger zone"
section explaining that the room ends for everyone and that the slug is the
confirmation, with a "Delete room" outline error button → `onDelete`. Footer:
"Done" → `close`.

The page only mounts the dialog when `canSettings` (owner or site admin). The
General and Security tabs show for the owner only; the Playback tab shows for
both, and its YouTube selector shows for the owner and site admins.

## `RoomSettings.vue`

Purpose: three-tab settings form — General (display name, slug), Security (join
password, default join role, admission info), Playback (YouTube player,
SponsorBlock).

Props: `controller: RoomSecurityController`, `isOwner?: boolean` (default true),
`signedIn?: boolean` (default false). Emits/exposes: none.

Children: `Tabs` (each `TabsContent` has `force-mount`, so panels stay mounted and drafts
survive tab switches), `Input`, `Button`, `Select`, `Badge`,
`RoomSponsorBlockSettings`.

State (all drafts):

| Ref | Initial value | Reset watch |
| --- | --- | --- |
| `password` | `''` | — |
| `roleDraft` | `security.defaultJoinRole` | `security.defaultJoinRole` |
| `youtubeDraft` | `toYoutubeDraft(controller.youtubeIframeOverride)` | same source |
| `nameDraft` | `controller.displayName ?? ''` | `controller.displayName` |
| `slugDraft` | `controller.slug ?? ''` | `controller.slug` |

Computed: `security` (`controller.security`), `settingsError`,
`settingsPending`.

Option tables: `roleItems` (`guest`, `cohost`); `youtubeItems` (`on` "IFrame
player", `off` "Proxy / HLS", `default` "Server default"); `tabItems` (General,
Security, Playback with slots `general`/`security`/`playback`).

Functions:

- `toYoutubeDraft(override)` — `true → 'on'`, `false → 'off'`, `null →
  'default'`.
- `onSetPassword(): Promise<void>` — `await controller.setPassword(password)`;
  clears the field only when it returned true
  (`PATCH {joinPassword}`). Empty input inside the controller returns false.
- `onSaveName(): Promise<void>` — `controller.setDisplayName(nameDraft)`
  (`PATCH {displayName}`, blank → null).
- `onSaveSlug(): Promise<void>` — `controller.setSlug(slugDraft)`
  (`PATCH {slug}`); on success the page's `onRoomRenamed` moves the URL.
- `onClearPassword(): Promise<void>` — `controller.clearPassword()` (`PATCH
  {joinPassword: null}`).
- `onRoleSelect(value: unknown): Promise<void>` — accepts only `guest` /
  `cohost`, updates `roleDraft`, awaits `controller.setDefaultRole(value)`
  (`PATCH {defaultRole}`).
- `onYoutubeSelect(value: unknown): Promise<void>` — accepts `on`/`off`/`default`,
  updates the draft, sends `true` / `false` / `null`
  (`PATCH {youtubeIframe}`).
- `formatUpdatedAt(value: string | null): string` — `'never'` for null; the
  RFC 3339 instant shown as a locale string through `utils/instant`
  (`formatInstantLocal`), or the raw value when it does not parse.

Template:

- General: name input (maxlength 64) + "Save name"; explanatory text; when
  `isOwner && signedIn` the slug input (maxlength 128) + "Save slug" and its
  note ("moves the room ... makes it permanent").
- Security: heading with a badge "Password on" / "No password"; owner-only
  explanatory text, password input + "Set password" (disabled while empty) and
  "Clear" (disabled when no password is set); owner-only default-join-role
  select; a line "Admission version N • password updated <date>".
- Playback: YouTube player select; `RoomSponsorBlockSettings` when `isOwner`.
- `settingsError` below the tabs.

Props not used for gating here: `signedIn` gates only the slug field; all other
fields rely on `isOwner`. The server is the authority on rejections.

Notes: the tab panels never unmount, so switching tabs sends no request. The
form does not pre-validate the slug; the server's rejection appears in
`settingsError` (and, for a PATCH rejected through `room:error`, in that text).

## `RoomSponsorBlockSettings.vue`

Purpose: the SponsorBlock section of the Playback tab.

Props: `controller: RoomSecurityController`. Emits/exposes: none.

Children: `Switch`, `Select`.

Computed: `settings = controller.sponsorBlock` (from the latest snapshot,
`DEFAULT_SPONSOR_SETTINGS` until one arrives), `pending =
controller.settingsPending`.

Constants: `modeItems` = `skip` "Skip", `show` "Show only", `off` "Off";
`SPONSOR_CATEGORIES` / `SPONSOR_CATEGORY_LABELS` from
`player/sponsorblock.ts` (sponsor, selfpromo, interaction, intro, outro,
preview, filler, music_offtopic).

Functions:

- `categoryLabel(category)` — the label table value or the raw category.
- `onToggle(enabled): Promise<void>` — `controller.setSponsorBlock({enabled})`
  (`PATCH {sponsorBlock: {enabled}}`).
- `onMode(category, value: unknown): Promise<void>` — accepts only
  `skip`/`show`/`off`, then `setSponsorBlock({categories: {[category]: value}})`
  (`PATCH {sponsorBlock: {categories}}`).

Template: heading, an explanatory paragraph (segments drawn on the seekbar,
skips are room-wide, owner/co-host can cancel or undo), a switch row labelled
"SponsorBlock in this room", then one row per category with a select
(`sponsorModeOf(settings, category)` as the model, width 9 rem). Rows are dimmed
(`opacity-60`) while SponsorBlock itself is off, but the selects remain editable
because a category mode is still stored; all controls are disabled only while
`pending`.

The section never guesses: after a PATCH the controller merges the answer and
the next snapshot; the switch and selects render from `settings`.

## `RoomPresence.vue`

Purpose: the viewers section at the bottom of the sidebar (or the Watchers tab
in the sheet): total count, one row per viewer, moderation menu where allowed.

Props: `users: PresenceUser[]`, `viewerRole: RoomRole | null`, `loading?: boolean`
(the room's first presence batch is pending: the count is hidden and loading rows
show in place of the list; `RoomSidebarBody` passes `viewersLoading`). Emits:
`setRole(userId, role: ParticipantRole)`, `kick(userId)`. Exposes: nothing.

Children: `DropdownMenu`, `RoomPresenceRow`, `UsersIcon`.

Composable/helpers: `useIntervalFn` (1 s tick), `serverNowEstimateMs`,
`presenceActions` from `presence-view.ts`.

Constants: `STALE_MS = 5_000` (dim). Nothing is hidden; the server removes
participants that never heartbeat (see the lifecycle leftovers module). State:
`nowMs = ref(Date.now())`, updated every second by `useIntervalFn`.

Functions:

- `ageMs(user)` — `null` when `user.updatedAt` is null; otherwise
  `serverNowEstimateMs(nowMs) - user.updatedAt` (age on the server clock).
- `isStale(user)` — unknown age (no heartbeat yet) or age > 5 s; the row is
  rendered at `opacity-50`. Every user is listed; none is filtered out.
- `menuItems(user): DropdownMenuItem[][]` — asks `presenceActions(user,
  viewerRole)`; builds:
  - `changeRole` → a checkbox item "Co-host", checked when
    `user.role === 'cohost'`, `onUpdateChecked` emits `setRole(userId,
    checked ? 'cohost' : 'guest')`.
  - `kick` → a destructive "Kick" item emitting `kick(userId)`.
  Returns `[]` when neither is allowed (the row then renders as a plain box).

Template: section `aria-label="Viewers"`, count with `aria-label="N viewers"`,
a list of rows; a row with menu items is a `<button>` (`aria-label="Actions for
<name>"`, hover background) wrapping `RoomPresenceRow` inside a dropdown that
opens upward (`side: 'top'`, `align: 'start'`); otherwise a plain div. "No
viewers yet." only once the room's presence batch has arrived and it is empty;
while `loading` the count is hidden and two loading rows show.

Moderation semantics (`presence-view.ts`): no actions on your own row, none for
guests; the owner may change role of guests/co-hosts and kick anyone but the
owner. Co-hosts get no viewer menu.

## `RoomPresenceRow.vue`

Purpose: one viewer row's content.

Props: `user: PresenceUser`. Emits/exposes: none.

Children: `Tooltip`, dynamic icon component (`CircleAlert`, `LoaderCircle`,
`Pause`, `Play`).

Helpers: `formatMs` (`stores/room-presence`), `roleClass`, `roleLabel`,
`stateLabel`, `tooltipText` (`presence-view.ts`).

Function `statusIcon(user)` — `CircleAlertIcon` when `user.error`, else
`LoaderCircleIcon` when `user.loading`, else `PauseIcon`/`PlayIcon` by
`user.paused`.

Template: tooltip with `tooltipText` (name · role · state, plus the error text),
no delay, above the row, forced light colours. Content: a role colour bar
(`role="img"`, `aria-label=roleLabel`), the name (truncated), a "You" dot when
`user.isSelf`, and a status pill with the state icon (spinning while loading,
destructive colour on error, `aria-label=stateLabel`) and `formatMs(positionMs)`.

## `presence-view.ts`

Pure helpers, unit-tested separately:

- `presenceActions(user, viewerRole)` — described above; returns
  `{changeRole, kick}`. `NO_ACTIONS` for self, null role, or a guest viewer.
- `roleLabel(role)` — `'Viewer'` for null, else capitalised role.
- `roleClass(role)` — owner `bg-destructive`, co-host `bg-primary`, else
  `bg-muted-foreground`.
- `stateLabel(user)` — `'Error'`, `'Buffering'` (when loading), `'Paused'`,
  `'Playing'`.
- `tooltipText(user)` — name, role label, state label, and the error text when
  present, joined with " · ".

## REST calls and toasts

`RoomPresence` emits; `RoomSidebarBody` wires them to
`useParticipantModeration`, which calls:

- `PUT /api/rooms/{id}/participants/{userId}/role` with `{role}` (owner only;
  anonymous callers add an `identity` pair).
- `POST /api/rooms/{id}/participants/{userId}/kick` with `{}` (or `{identity}`).

Failures raise the toast "Role not changed" / "Viewer not removed" with the
error text. Success has no local step: the snapshot and presence fan-out update
the list for everyone. The role change sends no WebSocket frame; the kick makes
the server send `room:kicked` to the removed viewer's sockets.
