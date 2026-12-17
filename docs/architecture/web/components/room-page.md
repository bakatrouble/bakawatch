# Room page

Source: `web/app/pages/Room.vue` (395 lines), route `/room/:id`, name `room`.
Related: `web/app/composables/useRoomConnection.ts`, `useRoomFeed.ts`,
`useRoomShell.ts`, `useRoomPlayback.ts`, `useRoomJoin.ts`, `useRoomDelete.ts`,
`useRoomSecurity.ts`, `usePlaylist.ts`, `useLocalShare.ts`,
`usePresenceReporter.ts`, `useViewerMediaPreferences.ts`,
`useSponsorBlockToasts.ts`, `useBufferingWaitToast.ts`, `useRoomErrorToast.ts`.

The page is the only owner of the room's `RoomSocket` and of the controllers it
passes to child components. All other room components are presentational or hold
only view state.

## Setup sequence

The setup body runs in this order; the order matters because later steps consume
earlier controllers.

1. `useRoute`, `useRouter`, `useSession()` (`session`, `fetchMe`).
2. `const socket = new RoomSocket()` — one socket per page instance.
3. `useRoomConnection({socket, route, router, session, fetchMe})` — returns
   `room`, `roomId`, `connected`, `role`, `selfUid`, `snapshotSeen`, `isOwner`,
   `canMutate`, `canSettings`, `canDelete`, and `bind`. Connecting happens in
   that composable's `onMounted`; the page binds handlers before mount.
4. `usePlaylist(socket, () => roomId.value, useRoomActionToast())` — playlist
   controller; REST failures become room-error toasts.
5. `useLocalShare(socket, () => roomId.value)` — local-file provider (answers
   `local-media:read`).
6. `getAnonymousPair()` — see below.
7. `useRoomSecurity(socket, {getRoomId, getAnonymousPair, onRoomRenamed})` —
   settings controller.
8. `useRoomErrorToast(socket, {onRoomMissing: () => router.push('/')})` — one
   toast per `room:error`; `room_not_found` also leaves the page.
9. `useParticipantModeration(() => roomId.value, getAnonymousPair)` — viewer
   role change/kick REST calls with error toasts.
10. `playerPane = ref<{getPlayer} | null>(null)`; `getPlayer()` reads it.
11. `useRoomShell({headerRef, layoutRef, panelRef, sheetBodyRef})` — sidebar
    collapse state (persisted), sheet/panel mode, drag state, `panelTab`,
    `settingsOpen`.
12. `providePlaybackRights(canMutate)` — provides the mutate flag to the player
    subtree (the player hides/disables its controls accordingly).
13. `useRoomJoin(socket, () => roomId.value)` — `needsPassword`,
    `passwordInvalid`, `onJoinRejected`, `onPasswordSubmit`,
    `onSnapshotSeen`.
14. `useRoomDelete(() => room.value, router)` — `confirmDelete`, `deleteBusy`,
    `deleteError`, `openDeleteDialog`, `onConfirmDelete`.
15. `useRoomFeed(getPlayer, () => selfUid.value, fallbackItems, () => roomId.value)`
    — the Pinia room store facade; `fallbackItems` maps the shell's
    `room.items` into `PlaylistSnapshotItem` shape with `ingestStatus: 'ready'`,
    empty URLs and null extras, used only until the first snapshot.
16. `usePresenceReporter(...)` — `participant:update` heartbeat every 2 s (and
    on demand), `canSend: () => true` because every joined viewer reports.
17. `useViewerMediaPreferences(...)` — per-viewer stream/caption choice, sends
    `viewer:media:preferences` (gated by `canMutate`), exposes `streams`,
    `captions`, `streamId`, `captionSelection`, `preferredSrc`,
    `preferredAudioSrc`, `chooseStream`, `onPlayerReady`.
18. `playerSrc = computed(() => preferredAudioSrc ?? preferredSrc ?? currentSrc)`
    — the player `src`; `currentSrc` stays the room's default (used to decide
    whether the stage is empty and for `isHls`).
19. `useLocalSourceRetry(socket, getRoomId, () => playerSrc.value)` — on a 403
    from a local source, remints the viewer capability once per source load.
20. `useRoomPlayback({socket, getRoomId, canSend: canMutate, isConnected,
    isSnapshotSeen})` — `sendPlayback`, `sendSeekPreview`, `sendCursorPoint`,
    `sendAdvanceEnded`, `sendSponsorCommand`.
21. `useSponsorBlockToasts({sponsor, canControl, send})` — skipping/skipped
    toasts with Cancel/Undo for owner and co-host.
22. `useBufferingWaitToast({playback, presence, selfUserId, canRelease: role === 'owner', onRelease: () => sendPlayback('playback:play')})`.
23. `connection.bind({feed, join, confirmDelete})` — registers socket handlers
    and the connect/teardown lifecycle.

## Functions defined in the page

- `getAnonymousPair(): AnonymousRoomPair | null` — returns `null` when the
  session is logged in or `selfUid` is unknown. Otherwise reads
  `ensureAnonymousIdentity()` (`localStorage` uid/secret, created on first use)
  and verifies `identity.uid === selfUid`; a mismatch returns `null`. The pair
  is sent on REST calls (settings PATCH, participant role/kick) so anonymous
  owners/co-hosts authenticate the same way as their socket join.
- `onRoomRenamed(nextId: string)` (option passed to `useRoomSecurity`) — updates
  `room.value`'s `id` and `slug` in place (when a room exists) and
  `router.replace({name:'room', params:{id: nextId}})`. This covers the slug
  upgrade answered by the settings PATCH. The socket-level `room:renamed` frame
  is handled separately in `useRoomConnection` (`socket.rejoin(next)`).
- `onPlayerReady(): void` — calls the feed's `onPlayerReady` (applies the room
  state to the freshly ready player) and then `applyPrefsToPlayer()` (applies
  the viewer's stream/caption choice).

Computed: `playerSrc` (above). Template refs: `playerPane`, `headerRef`,
`layoutRef`, `panelRef`, `sheetBodyRef`. `defineExpose({handleRoomDeleted: connection.handleRoomDeleted})`
exposes the remote-delete handler for tests/other callers (comment: "the page
owns every dialog"; `handleRoomDeleted` is also registered on `room:deleted`).

## WebSocket traffic caused by the page

| Trigger | Frame |
| --- | --- |
| mount | connect + `room:join` (identity: session cookie, or anonymous uid+secret, `sessionKind: 'room'`) |
| join rejected with password reasons | `room:join` retried by `socket.retryJoin(password)` from the prompt |
| password accepted | server sends `room:snapshot`; `useJoinPassword.onSnapshotSeen` clears the prompt |
| player `local-play` | `playback:play {currentTimeMs}` (only `canMutate`) |
| player `local-pause` | `playback:pause {currentTimeMs}` (only `canMutate`) |
| player `local-seek` | `playback:seek {targetMs}` |
| player `local-seek-progress` | `playback:seek {targetMs, inProgress: true}` |
| player `local-ended` | `playlist:advance {itemId, reason:'ended'}` (any joined viewer; connected + snapshot seen) |
| player `seek-preview` | `seek:preview {active, targetMs?}` (mutating roles, connected, snapshot seen) |
| player `cursor-point` | `cursor:point {active, x?, y?}` (any joined viewer) |
| player `stream-change` | `viewer:media:preferences {itemId, streamId}` (mutating roles) |
| player `presence-change` | `participant:update` immediately via `reporter.reportNow()` |
| 2 s heartbeat / playhead drift ≥ 750 ms / flag flip | `participant:update {paused, loading, error, currentTimeMs}` |
| playlist panel actions | `playlist:preview`, `playlist:advance` (see [playlist.md](playlist.md)) |
| local file share | `local-media:ready`, `local-media:chunk` answers (see [../../logic/composables-media.md](../logic/composables-media.md)) |
| SponsorBlock toast action | `sponsorblock:cancel` / `sponsorblock:undo` |

REST traffic: `GET /api/me` (connection setup), playlist `/api/rooms/{id}/playlist/*`
mutations, `PATCH /api/rooms/{id}/settings` (settings dialog),
`PUT /api/rooms/{id}/participants/{uid}/role`, `POST .../participants/{uid}/kick`,
`DELETE /api/rooms/{id}` (delete dialog), `GET /api/me/rooms` only when the My
rooms dialog is opened.

Inbound frames registered in `connection.bind`: `room:snapshot`,
`room:control`, `presence:batch`, `session:capabilities`, `session:clock`,
`room:deleted`, `room:renamed`, `room:kicked`, `room:join:rejected`. The
playlist, local-share, security and media-preference composables register their
own handlers on the same socket (`playlist:preview:result`, `room:error`,
`room:admission:changed`, `local-media:read`, `room:snapshot`).

## Template structure

```mermaid
flowchart TB
    page["div.room-page"] --> picker["LocalFilePicker (hidden input)"]
    page --> header["RoomHeader (v-if room)"]
    page --> layout["div.room-layout (v-if room)"]
    page --> settings["RoomSettingsDialog (v-if canSettings)"]
    page --> del["DeleteRoomDialog (v-if confirmDelete)"]
    page --> footer["RoomFooter"]
    page --> skeleton["RoomSkeleton (v-else, no room yet)"]

    layout --> track["div.room-track (room-track-open when panelOpen)"]
    track --> area["RoomPlayerArea"]
    track --> aside["aside.room-sidebar"]
    layout --> strip["button.room-strip-close (mobile panel open)"]

    aside --> handle["RoomSheetHandle"]
    aside --> head["RoomSidebarHead"]
    aside --> body["div.room-sidebar-inner > RoomSidebarBody"]

    head --> tabs["RoomSidebarTabs"]
    head --> actions["RoomSidebarActions > EmbedsPopover"]
    body --> playlist["PlaylistPanel"]
    body --> logs["RoomActionLog (embedded)"]
    body --> presence["RoomPresence > RoomPresenceRow"]

    area --> stage["RoomStage"]
    stage --> jp["JoinPasswordPrompt (needsPassword)"]
    stage --> player["RoomPlayer (currentSrc)"]
    stage --> empty["RoomStageEmpty"]

    footer --> pill["RoomSheetPill (sheet mode, collapsed)"]
```

### Props/events wiring

`RoomHeader` receives `slug`, `panel-open`, `paused` (`playback?.paused ?? null`),
`media-name` (`currentItem?.name ?? 'None'`), `media-author`,
`media-source-url`; listens `toggle-panel` → `onToggleClick`.

`div.room-layout` classes: `room-layout-sheet` in sheet mode,
`room-layout-dragging` while `sheet.dragging`; inline style
`sheet.layoutStyle` (`--sheet-drag`).

`RoomPlayerArea` receives `inert` (`mobilePanelOpen`), `current-src`
(`currentSrc`; empty → empty-stage card), `src` (`playerSrc`), `use-hls`
(`isHls`), `item`, `name`, `sponsor-marks`, `playback-rate` (`roomRate`),
`room-id`, `youtube-iframe`, `remote-seeker` (`seekPreviewText`),
`remote-pointers`, `advance-on-ended` (`advanceOnEndedId`), `streams`,
`captions`, `stream-id`, `caption`, `needs-password`, `password-invalid`.
Events: `submit` → `onPasswordSubmit`; `ready` → `onPlayerReady`; `stream-change`
→ `chooseStream`; `local-play`/`local-pause`/`local-seek`/
`local-seek-progress` → the matching `sendPlayback`; `local-ended` →
`sendAdvanceEnded`; `presence-change` → `reporter.reportNow()`;
`seek-preview` → `sendSeekPreview`; `cursor-point` → `sendCursorPoint`.

`aside.room-sidebar`: `room-sidebar-collapsed` when collapsed, `tabindex="-1"`,
`inert` when collapsed (focus target for the side panel). `RoomSheetHandle`
gets `sheet.grab`. `RoomSidebarHead` gets `panel-tab`, `show-watchers`
(`sheetMode`), `room-id`, `can-mutate`, `can-settings`; events `update:tab`
(writes `panelTab`), `settings-click` (`settingsOpen = true`), `close`
(`sheet.close()`), and the four sheet pointer events.

`RoomSidebarBody` gets `panel-tab`, `sheet-mode`, `can-mutate`,
`items` (`panelItems`), `playlist`, `share` (`localShare`), `users`
(`presenceUsers`), `viewer-role` (`role`), `moderation`.

`button.room-strip-close` (rendered when `mobilePanelOpen`): `@click`
`sidebarCollapsed = true`.

`RoomSettingsDialog` gets `controller` (`security`), `is-owner`,
`signed-in` (`session.userId !== null`), `can-delete`, `:open="settingsOpen"`;
`close` → `settingsOpen = false`; `delete-click` → `openDeleteDialog`.

`DeleteRoomDialog` gets `slug` (`room.slug`), `busy`, `server-error`; `close` →
`confirmDelete = false`; `confirm` → `onConfirmDelete`.

`RoomSheetPill` gets `show` (`sheetMode && sidebarCollapsed`), `tab`
(`panelTab`), `count` (`panelItems.length`); receives the pill pointer handlers
and `@click="sheet.pillClick(onToggleClick)"`.

The skeleton renders while `room === null` (i.e. until the first render after
setup; `useRoomConnection` sets `room` in its `onMounted` before connecting).

### User actions on this page

| Action | Effect |
| --- | --- |
| Header panel toggle | `onToggleClick`: in sheet mode with the panel open it closes the sheet; otherwise toggles the collapsed flag |
| Header "Copy room link" | copies `origin/room/<slug>` (see `RoomHeader`) |
| Sidebar tab buttons | switch `panelTab` (`playlist` / `logs`, plus `watchers` in sheet mode) |
| Sidebar Embeds / Settings icons | popover / `settingsOpen = true` |
| Sidebar close X | `sheet.close()` |
| Grab handle or header row drag | sheet drag (open/closed snapping) |
| Footer pill click/drag | opens the sheet (`pillClick`), drag up opens it |
| Strip beside the video (mobile panel) | closes the panel |
| Settings → Delete room | `openDeleteDialog` → confirmation dialog → `DELETE /api/rooms/{id}` → `/` |
| Password prompt submit | `socket.retryJoin(password)` |

## State machine: connection and join

```mermaid
stateDiagram-v2
    [*] --> connecting
    connecting --> open: status open
    open --> joined: room:snapshot
    open --> passwordGate: room:join:rejected password_required
    open --> refused: room:join:rejected other reason
    passwordGate --> joined: retryJoin accepted
    passwordGate --> passwordGate: invalid_password
    joined --> reconnecting: socket drop
    reconnecting --> joined: rejoin + snapshot
    joined --> left: room:kicked / room:deleted
    left --> [*]
    refused --> [*]: toast only, page stays
```

Notes:

- `connected` is `socket.status === 'open'`; `snapshotSeen` is set by the first
  `room:snapshot`. Senders that need a joined viewer check both.
- A room switch (the route id changes while the page stays mounted, for example
  from My rooms) is a rejoin: `useRoomConnection` resets `snapshotSeen`, empties
  the room shell, and calls `socket.rejoin(next)`, which retires the old id (see
  [realtime.md](../logic/realtime.md)). The store resets the room's content, presence,
  and viewer state in the same flush (`ensureRoom`). Until the new snapshot arrives,
  `RoomSidebarBody` passes `loading` (`!snapshotSeen`) to the playlist and
  `viewersLoading` (`!snapshotSeen || !presenceLoaded`) to the viewers strip, so no
  empty-room copy flashes for a room that has not answered yet.
- A join refused as `room_not_found` shows the not-found state (toast "This room does
  not exist.", leave to `/`). Any other rejected join that is not a password error
  becomes a toast ("Cannot join this room") and the page stays as it is.
- `room:kicked` shows "You were removed from this room" and pushes `/`;
  `room:deleted` clears the delete dialog, warns "This room was deleted." and
  pushes `/`.
- `room_not_found` from `room:error` also pushes `/` after the toast.
