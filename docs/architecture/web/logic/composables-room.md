# Room composables

Page-level logic for the room screens. Each section covers one source file in
`web/packages/app/src/composables/`. Playlist files are in
[composables-playlist.md](composables-playlist.md), local media / preferences in
[composables-media.md](composables-media.md), and room settings, moderation and
account helpers in [composables-misc.md](composables-misc.md).

## Room page lifecycle

`useRoomConnection` owns the socket lifetime; the page calls `bind({feed, join,
confirmDelete})` once during setup, and everything else hangs off that.

```mermaid
sequenceDiagram
    participant Page as Room.vue
    participant Conn as useRoomConnection
    participant Sess as session store
    participant Sock as RoomSocket
    participant Feed as useRoomFeed
    participant Store as room store

    Page->>Conn: bind(feed, join, confirmDelete)
    Note over Conn: onMounted
    Conn->>Sock: onStatusChange = ...
    Conn->>Sock: on(room:snapshot, room:control, presence:batch, ...)
    Conn->>Sess: fetchMe()
    Sess-->>Conn: Session
    alt me.userId === null
        Conn->>Conn: ensureAnonymousIdentity()
        Conn->>Sock: connect with roomId, userId, userSecret, sessionKind "room"
    else logged in
        Conn->>Sock: connect with roomId, username, sessionKind "room"
    end
    Sock-->>Conn: status open, then room:join
    Sock-->>Conn: room:snapshot
    Conn->>Feed: onSnapshot(message)
    Feed->>Store: onSnapshot(message)
    Store-->>Feed: roomId
    Conn->>Conn: adoptRoomId when created or renamed
    Conn->>Page: router.replace to the room route with the new id
    Note over Conn: onBeforeUnmount
    Conn->>Sock: close()
```

## `useRoomRename.ts`

Purpose: the slug rename move every room surface shares. Registers the
`room:renamed` frame on the page's socket and returns `moveTo(nextId)`.

- Frame: `nextRoomId` is read through `unwrapPayload`. A missing or empty id
  is logged with `console.error` and moves nothing.
- Move: `beforeMove(nextId)` (the page's own room state; only the room page
  passes one), then `socket.rejoin(nextId)`, then `router.replace` to
  `{ name: routeName, params: { id: nextId }, query }`. A refused navigation
  is logged with `console.error`.
- Used by `Room.vue` (through `useRoomConnection`, which also keeps
  `joinedId` and the store's room id) and by `Player.vue`, `Embed.vue` and
  `Control.vue` (route names `player`, `embed`, `control`; no `beforeMove`).

## `useRoomConnection.ts`

Purpose: the socket lifecycle and status, the route-derived room id, the
viewer's role and identity, and the S2C frames the page's features do not own
(`room:snapshot`, `room:renamed`, `session:capabilities`, `room:deleted`,
`room:kicked`).

### Exported types

| Type | Fields |
| --- | --- |
| `RoomFeedHandlers` | `onSnapshot(message): string \| null`, `onControl`, `onPresence`, `onClock`, `onCapabilities` (all `MessageHandler` except the first). |
| `RoomConnectionBindings` | `feed: RoomFeedHandlers`; `join: { onJoinRejected: MessageHandler; onSnapshotSeen: () => void }`; `confirmDelete: Ref<boolean>` (cleared when the room is deleted while its dialog is open). |
| `RoomConnectionOptions` | `socket: RoomSocket`, `route: RouteLocationNormalizedLoaded`, `router: Router`, `session: Ref<Session>`, `fetchMe: () => Promise<Session>`. |

### Returned refs and getters

| Member | Type | Meaning |
| --- | --- | --- |
| `room` | `Ref<RoomDetail \| null>` | Placeholder record; built on mount from the route, then updated with the server id/slug. |
| `roomId` | `ComputedRef<string>` | `route.params.id`, first element when it is an array, `''` when absent. |
| `connected` | `Ref<boolean>` | `status === 'open'`. |
| `role` | `Ref<RoomRole \| null>` | From `session:capabilities`. |
| `selfUid` | `Ref<string \| null>` | Anonymous uid or the account user id. |
| `snapshotSeen` | `Ref<boolean>` | Set on the first `room:snapshot`; gates presence/seek-preview sends. |
| `isOwner` | `ComputedRef<boolean>` | `role === 'owner'`. |
| `canMutate` | `ComputedRef<boolean>` | Owner or co-host. |
| `canSettings` | `ComputedRef<boolean>` | `room !== null && (canMutate \|\| session.role === 'admin')`. |
| `canDelete` | `ComputedRef<boolean>` | `room !== null && (isOwner \|\| session.role === 'admin')`. |
| `renameTo` | `(nextId: string) => void` | The REST rename answer's move (`useRoomRename.moveTo`); see below. |

### Methods

| Method | Inputs | Output | Purpose and side effects |
| --- | --- | --- | --- |
| `bind(next)` | `RoomConnectionBindings` | `void` | Stores the bindings and registers the lifecycle. Call once per page setup, after the feature handlers exist. See below. |
| `handleRoomDeleted()` | — | `Promise<void>` | Returns without bindings. Sets `confirmDelete = false`, shows `toasts.warning('Room deleted', 'This room was deleted.')`, `router.push('/')`. |
| `handleRoomNotFound()` | — | `Promise<void>` | Returns without bindings. Shows `toasts.warning('Room not found', 'This room does not exist.')`, `router.push('/')`. |
| `handleRoomKicked()` | — | `Promise<void>` | Shows `toasts.warning('You were removed from this room')`, `router.push('/')`. The socket closes with the page. |

### Internal functions

| Function | Purpose |
| --- | --- |
| `handleSnapshot(message)` | Guard on bindings; calls `bindings.join.onSnapshotSeen()`; sets `snapshotSeen`; `snapshotId = bindings.feed.onSnapshot(message)`; when the returned id differs from the route id and `room` is non-null (a slug rename) → `adoptRoomId`. |
| `onJoinRejected(message)` | `room_not_found` → `handleRoomNotFound()` ("This room does not exist." toast, leave to `/`, no retry); any other reason → `bindings.join.onJoinRejected(message)`. |
| `adoptRoomId(id)` | Sets `room = {...room, id, slug: id}` (only when `room` exists) and `router.replace({name: 'room', params: {id}})`. |
| `onSocketRenamed(message)` | `nextRoomId` from `unwrapPayload(message)`; ignores empty/non-string; `socket.rejoin(next)` then `adoptRoomId(next)`. The re-join is harmless when the owner's own PATCH already moved the URL. |
| `onCapabilities(message)` | `toRoomRole(frame)` sets `role`; otherwise `canMutate === true` → `'cohost'`, `false` → `'guest'`. Mirrors `room.isOwner`. Then forwards the frame to `bindings.feed.onCapabilities` so the viewer token is kept. |

`bind` registers, inside `onMounted`:

- `socket.onStatusChange = status => { connected = status === 'open';
  connectionToast.onStatus(status); }`
- `socket.on('room:snapshot', handleSnapshot)`,
  `'room:control'` → `feed.onControl`, `'presence:batch'` → `feed.onPresence`,
  `'session:capabilities'` → `onCapabilities`, `'session:clock'` →
  `feed.onClock`, `'room:deleted'`, `'room:renamed'`, `'room:kicked'`,
  `'room:join:rejected'` → `join.onJoinRejected`.
- an async connect (`connectRoom`, also the retry): `me = await loadSession()`
  (`useSessionLoad`; a failed `GET /api/me` sets `sessionFailed` and the page
  shows `SessionLoadError` with Retry instead of the skeleton); `id = roomId`
  (the room exists; creation happened over REST); `room = {id, slug: id,
  isOwner: false, itemCount: 0, items: []}`; then `socket.connect` with
  `roomId: id`, `sessionKind: 'room'` and either the anonymous pair (plus
  `selfUid = uid`) or `username` = trimmed `displayName`, else `username`, else
  `'Member'`.

`onBeforeUnmount` runs `connectionToast.dispose()`, `toasts.dispose()` and
`socket.close()`. A failed `fetchMe` rejects the async block: no `connect` runs
and the rejection is unhandled by this module (the page/route guard is expected
to have a session already).

## `useRoomFeed.ts`

A facade over the `room` store. Owns no state; binds the page's getters to the
store and keeps the shape the room pages expect.

| Input | Type | Use |
| --- | --- | --- |
| `getPlayer` | `() => RoomPlayerApi \| null` | Sync target for `room:control`, `session:clock` and `currentSrc` changes. |
| `getSelfUid` | `() => string \| null` | Written to the store before snapshots/controls. |
| `getFallbackItems` | `() => PlaylistSnapshotItem[]` | Shell rows until the first snapshot. |
| `getRoomId` | `() => string` (optional) | Enables `ensureRoom` on change and `resetRoom` on unmount. |

Watchers set up on creation:

| Watch | Effect |
| --- | --- |
| `getRoomId` (immediate) | `store.ensureRoom(id)`; `onBeforeUnmount(() => store.resetRoom())` when the getter is given. |
| `getSelfUid` (immediate) | `store.setSelfUid(uid)`. |
| `getFallbackItems` (immediate) | `store.setFallbackItems(items)`. |
| `store.currentSrc` | After `nextTick()`, `store.applyToPlayer(getPlayer())`. |

Returned handlers (registered by `useRoomConnection`):

| Handler | Behaviour |
| --- | --- |
| `onSnapshot(message)` | Refreshes `selfUid` and `fallbackItems` from the getters, then returns `store.onSnapshot(message)` (the room id string or `null`). |
| `onControl(message)` | Refreshes `selfUid`, calls `store.onControl(message, getPlayer())`, then `remotePointers.set(message.pointers)`. |
| `onPresence(message)` | `store.onPresence(message)`. |
| `onCapabilities(message)` | `store.onCapabilities(message)`. |
| `onClock(message)` | When `message.serverNowMs` is numeric, `observeServerNowMs(stamp)`; then `store.applyToPlayer(getPlayer())`, so a missed play/pause or drift is corrected within about a second. |
| `onPlayerReady()` | `store.onPlayerReady(getPlayer())`. |

Also returned: `storeToRefs` of `panelItems`, `currentItem`, `currentName`,
`advanceOnEndedId`, `currentSrc`, `isHls`, `roomRate`, `playback`,
`youtubeIframe`, `presenceUsers`,
`seekPreviewText`, `sponsor`, `sponsorMarks`, `selfUid`, `seekerNames`; and
`remotePointers` (the `views` computed of `useRemotePointers(selfUid,
seekerNames)`).

## `useRoomShell.ts`

Sidebar collapsed state, the narrow-screen container, its gestures, and the
tab/settings flags. The page owns the element refs and passes them in.

`RoomShellElements`: `headerRef` (`{focusToggle()} | null`), `layoutRef`,
`panelRef`, `sheetBodyRef`.

Internals and returned members:

| Member | Kind | Purpose |
| --- | --- | --- |
| `sidebarCollapsed`, `panelOpen`, `toggleSidebar` | from `useSidebarCollapsed` | Persisted collapse state. |
| `sheetMode` | from `useMobileRoomLayout` | Bottom-sheet layout on narrow screens. |
| `mobilePanelOpen` | from `useRoomSidePanel` | Side panel covers the stage. |
| `sheet` | from `useBottomSheet` | `{layoutStyle, grab, pill, pillClick, close, dragging}`. |
| `onToggleClick()` | function | In sheet mode with the panel open → `sheet.close()`; otherwise `toggleSidebar()`. |
| `panelTab` | `Ref<SidebarTab>` | Starts `'playlist'`; `watch(sheetMode)` falls back to `'playlist'` when the sheet closes while `'watchers'` is selected (the Watchers tab exists only in the sheet). |
| `settingsOpen` | `Ref<boolean>` | Room settings dialog flag. |

## `useRoomSidePanel.ts`

Mobile side-panel behaviour: swipe open/close and focus hand-off. CSS owns the
motion.

Exports: `WIDE_LAYOUT_QUERY = '(min-width: 1024px)'` (shared with the mobile
layout composable), `SWIPE_THRESHOLD_PX = 60`, `RoomSidePanelOptions`
(`layoutEl`, `panelEl`, `collapsed`, `focusToggle`, `sheetMode`).

| Member | Behaviour |
| --- | --- |
| `isWide` | `useMediaQuery(WIDE_LAYOUT_QUERY)`. |
| `mobilePanelOpen` | `!isWide && !sheetMode && !collapsed` — the panel covers the stage. |
| `watch(collapsed)` | On narrow screens only: collapsed → `focusToggle()` (returns focus to the header toggle); opened → `focusPanelOnOpen()`. |
| `focusPanelOnOpen()` (internal) | `await nextTick()` then `panelEl?.focus({preventScroll: true})` (the panel loses `inert` in the same flush; `preventScroll` avoids shifting the clipped track). |
| `useSwipe(layoutEl, ...)` | Threshold 60 px, passive. Ignored on wide screens and in sheet mode. Swipe left opens a collapsed panel, swipe right collapses an open one. |

## `useBottomSheet.ts`

Drag-to-close / drag-to-open for the sidebar as a bottom sheet. The drag distance
is one value, `offset` (px pulled down from the open position), published to the
layout as the CSS variable `--sheet-drag`; `RoomLayout.css` grows the stage and
moves the sheet by the same amount, so the video always ends where the sheet
begins.

Exports:

| Symbol | Definition |
| --- | --- |
| `SHEET_CLOSE_FRACTION` | `0.4` |
| `SHEET_FLICK_PX_PER_MS` | `0.5` |
| `PILL_DRAG_PX` | `8` |
| `SheetRelease` (interface) | `{ offset, height, velocity }` |
| `shouldCloseSheet(release)` | `offset > 0 && (offset >= height * 0.4 \|\| velocity > 0.5)` |
| `shouldOpenSheet(release)` | `offset <= height * 0.6 \|\| velocity < -0.5` |
| `BottomSheetOptions` | `sheetEl`, `layoutEl`, `bodyEl`, `enabled`, `collapsed` (all refs) |
| `useBottomSheet(options)` | Returns `{ layoutStyle, grab, pill, pillClick, close, dragging }` |

Internals and returned members:

| Member | Purpose |
| --- | --- |
| `offset`, `dragging` | Reactive pull distance and drag flag. |
| `layoutStyle` | `{ '--sheet-drag': '<offset>px' }` for the layout element. |
| `active()` | `enabled && !collapsed && !closing`. |
| `sheetHeight()` | `sheetEl.offsetHeight + offset` (pulling down shortens the rendered element). |
| `startDrag(y, t)` / `measure(y, t)` / `track(y, t)` | Reset the drag, compute velocity `(dy/dt)` and clamp `offset` to `[0, sheetHeight]`. |
| `finishClose()` | Clears `closing`, zeroes `offset`, sets `collapsed = true`. |
| `animateClose()` | Sets `closing`; when the layout element exists, motion is allowed and the delta is ≥ 1 px, listens for `transitionend` on `--sheet-drag` (target = layout element) before `finishClose`; otherwise closes immediately. |
| `release()` | Ends tracking; `shouldCloseSheet` → `animateClose()`, else `offset = 0`. |
| `close()` | Public close with the same animation; no-op unless `active()`. |
| `grab` | Handle/title-row handlers `{pointerdown, pointermove, pointerup, pointercancel}`; pointer capture; ignores events on `button, a, input, select, textarea`. |
| `pill` | Handlers for the closed sheet's footer pill: a drag up of ≥ 8 px opens (`openFromPill`), release decides open vs close from `shouldOpenSheet`. |
| `openFromPill()` | Sets `collapsed = false`, then positions the offset from the pill travel after `nextTick`. |
| `slideOpen(onOpen)` | Opens with the layout transition: `onOpen()`, `nextTick`, `offset = sheetHeight`, `nextTick`, force layout read, `offset = 0`. |
| `pillClick(onOpen)` | The click after a drag does nothing; off the sheet layout or under reduced motion it just calls `onOpen()`; otherwise `slideOpen`. |
| `onBodyTouchStart/Move/End` (internal) | Swipe-to-close from the sheet body: arms only at `scrollTop === 0`; the first downward move takes over (`preventDefault`); `touchend`/`touchcancel` release. |
| `attach`/`detach` (internal) | `touchstart` (passive), `touchmove` (non-passive), `touchend`, `touchcancel` on `bodyEl`; re-attached when the ref changes. |
| Watches | `collapsed` → zero offset and stop dragging; `bodyEl` → re-attach. `onBeforeUnmount` detaches. |

Side effects: the CSS variable (through `layoutStyle`), pointer capture, and one
`transitionend` listener per animated close. `prefers-reduced-motion: reduce`
is honoured by skipping the animation.

## `useSidebarCollapsed.ts`

| Symbol | Purpose |
| --- | --- |
| `SIDEBAR_STORAGE_KEY` | `'bakawatch.room.sidebar'`. |
| `SidebarStoredState` | `'open' \| 'collapsed'`. |
| `serializeSidebarState(collapsed)` | Boolean → stored string. |
| `resolveSidebarCollapsed(stored, wideViewport)` | Stored `'open'`/`'collapsed'` wins; absent/corrupt → collapsed on narrow screens (`!wideViewport`). |
| `useSidebarCollapsed()` | Returns `{ sidebarCollapsed, panelOpen, toggleSidebar, expandSidebar }`. |

Internals: `WIDE_VIEWPORT_QUERY = '(min-width: 1024px)'` is read **once** at
creation (`useMediaQuery(...).value`) so resizing never flips the sidebar on its
own. `useLocalStorage` uses the same key and raw strings as before, with
`writeDefaults: false`, `listenToStorageChanges: false`, `flush: 'sync'`,
`initOnMounted: true`, silent `onError`. `sidebarCollapsed` is a writable
computed (`resolveSidebarCollapsed` on get, `serializeSidebarState` on set);
`panelOpen = !sidebarCollapsed`.

## `useMobileRoomLayout.ts`

| Symbol | Purpose |
| --- | --- |
| `PHONE_LANDSCAPE_QUERY` | `'(orientation: landscape) and (max-height: 500px)'`. |
| `useMobileRoomLayout()` | Returns `{ sheetMode, mobileRoomLayout, setMobileRoomLayout }`. |

`sheetMode = !isWide && !phoneLandscape && prefs.mobileRoomLayout === 'sheet'`.
Desktop (≥ 1024 px) ignores the setting; landscape phones always use the side
panel. `mobileRoomLayout` is a getter over `devicePrefs`; `setMobileRoomLayout`
is the store action (localStorage write).

## `useJoinPassword.ts`

Join-password gate (and the other join/create rejections). Submits through
`socket.retryJoin`, so the password stays in memory only.

| Member | Type | Behaviour |
| --- | --- | --- |
| `needsPassword` | `Ref<boolean>` | Shows the prompt. |
| `passwordInvalid` | `Ref<boolean>` | Wrong password (vs. password required). |
| `onJoinRejected(message)` | handler | Reads `frame.reason ?? frame.code ?? message.reason ?? message.code` after `unwrapPayload`. `password_required` / `invalid_password` → show the prompt (and `passwordInvalid` for the latter), clear the error, `logRoomJoin(reason, undefined, roomId)`. Anything else → `onOtherError(message)` and `logRoomJoin('rejected', reason || 'room-error', roomId)`. `room_not_found` is handled by the connection before this handler (see above). Creation refusals are not join reasons. |
| `onPasswordSubmit(password)` | function | Clears the error, `socket.retryJoin(password)`. Telemetry: none here. |
| `onSnapshotSeen()` | function | Clears `needsPassword`, `passwordInvalid` and the error. |

## `useRoomJoin.ts`

Wraps `useJoinPassword` with the room toasts: the password-gate error text goes
to `toasts.error('Cannot join this room', text)` (only non-empty text), and any
other rejection becomes `toasts.error('Cannot join this room', message.message)`
with `'Room error.'` as fallback. Returns the `useJoinPassword` shape.

## `useRoomPlayback.ts`

Playback and ephemeral senders, each gated on the caller's state.

Exports: `PlaybackSendType = 'playback:play' | 'playback:pause' |
'playback:seek'`; `SponsorCommandType = 'sponsorblock:cancel' |
'sponsorblock:undo'`.

Options: `socket`, `getRoomId`, `canSend`, `isConnected`, `isSnapshotSeen`.

| Sender | Gate | WS frame | Side effects |
| --- | --- | --- | --- |
| `sendPlayback(type, positionMs?, inProgress = false)` | `canSend()` | `{type, roomId, currentTimeMs?}` (`targetMs` for `playback:seek`), plus `inProgress: true` when set | `playerLog('send', type, {field: positionMs ?? null})` before sending. |
| `sendSeekPreview(active, targetMs)` | `canSend() && isConnected() && isSnapshotSeen()` | `{type: 'seek:preview', roomId, active, targetMs?}` (`targetMs` only when active and non-null) | `logSeekPreview(active, targetMs, roomId)`. |
| `sendCursorPoint(active, x?, y?)` | `isConnected() && isSnapshotSeen()` | `{type: 'cursor:point', roomId, active, x?, y?}` (coordinates only when active) | None. Any joined member, guests included. |
| `sendAdvanceEnded(itemId)` | `isConnected() && isSnapshotSeen() && itemId !== ''` | `{type: 'playlist:advance', roomId, itemId, reason: 'ended'}` | None. Not `canSend`-gated: end-of-media is a viewer report. |
| `sendSponsorCommand(type)` | `canSend()` | `{type, roomId}` | None. |

All sends go through `socket.send`, whose boolean result the callers here ignore.

## `usePresenceReporter.ts`

Presence heartbeat sender. Exports `PRESENCE_HEARTBEAT_MS = 2000`,
`PRESENCE_DRIFT_MS = 750`, `IDLE_PRESENCE` (`{paused: true, loading: false,
error: null, currentTimeMs: 0}`), `PresenceReporterOptions`, and
`usePresenceReporter` returning `{ reportNow }`. `IDLE_PRESENCE` is sent only when
there is no player; while a player exists but has no state yet nothing is sent.

| Member | Behaviour |
| --- | --- |
| `readState()` (internal) | `IDLE_PRESENCE` only when `getPlayer()` returns no player; otherwise `getPresenceState()`, which may be `null` (a player with no state yet). A throw is logged with `console.error` and yields `null`. |
| `sameError(a, b)` (internal) | Compares error strings with `null` normalised to `''`. |
| `shouldSend(now, roomId, state)` (internal) | True when nothing was sent yet, the room changed, `paused`/`loading` flipped, the error string changed, the playhead moved ≥ 750 ms, or ≥ 2000 ms elapsed. |
| `send(roomId, state)` (internal) | `socket.send({type: 'participant:update', roomId, paused, loading, error, currentTimeMs: Math.round(...)})`; on success records the snapshot, timestamp and room, and calls `notePresenceSend(undefined, roomId)`. |
| `tick()` (internal) | No-op unless `isJoined()` and `canSend()` and `roomId !== ''`; then a `null` state from `readState()` sends nothing, otherwise `shouldSend` → `send`. |
| `reportNow()` | Public nudge for player flips; equals `tick()`. |
| `useIntervalFn(tick, 500)` | The poll (`PRESENCE_POLL_MS`); stopped automatically on unmount by VueUse. |

No timer is created manually; the poll is the only timer.

## `useSeekPreview.ts` (player surface sender)

Distinct from `stores/room-seek-preview.ts` (which renders *another* viewer's
preview). This one throttles the outgoing `seek:preview` frames while scrubbing.

| Constant | Value |
| --- | --- |
| `SEEK_PREVIEW_THROTTLE_MS` | `200` |
| `SEEK_END_DEBOUNCE_MS` | `250` |

`useSeekPreview(emit)` where `emit(active, targetMs)` is the caller's emit
function. Returns:

| Member | Behaviour |
| --- | --- |
| `onScrub(targetSec)` | Drops calls closer than 200 ms; otherwise emits `(true, round(max(0, targetSec * 1000)))`. |
| `scheduleSeekEnd()` | Debounced 250 ms: resets the throttle window and emits `(false, null)`. |
| `dispose()` | Clears the debounce timer. |

## `useCursorPointer.ts`

Local side of the shared pointer (`cursor:point`). While the activation is held
over the picture, the local marker follows the pointer and positions are sent
throttled, normalized to the picture rect. Release (button up, key up, leaving
the picture, window blur, tab hidden, sharing disabled) sends `active: false`.
Never seeks.

Options (`CursorPointerOptions`): `box` (element ref), `enabled` (sharing on and
the picture is a native video), `activation`, `keyCode`, `rect()` (picture rect
in box-local pixels), `send(active, x?, y?)`.

Returns `{ held, local }`: `held` is the activation-down flag, `local` the
normalized point while inside the picture (or `null`).

Internal members:

| Member | Purpose |
| --- | --- |
| `BUTTON_FOR` | `{right: 2, middle: 1}` mouse button numbers. |
| `lastClient`, `lastSent`, `lastSentAt`, `flushTimer`, `heartbeat` | Non-reactive bookkeeping. |
| `clearTimers()` | Clears the flush timeout and heartbeat interval. |
| `sendClear()` | Sends `active: false` once when something was last sent. |
| `sendPosition()` | Sends now, or arms one trailing timeout for the rest of the `CURSOR_POINT_SEND_INTERVAL_MS` window. |
| `startHeartbeat()` | `CURSOR_POINT_HEARTBEAT_MS` interval re-sending the last point while a marker is alive. |
| `track(clientX, clientY)` | Records `lastClient`; when held, converts to a normalized point (`toNormalized`), clears when outside the picture, else sets `local`, sends and starts the heartbeat. |
| `engage()` / `release()` | Start/stop a hold; `engage` adds window `pointerup`, `blur` and (key mode) `keyup` listeners; `release` removes them. |
| `onWindowPointerUp`, `onKeyUp`, `onKeyDown` | Release on the matching button/key; `KeyDown` ignores repeats, typing targets (`INPUT`, `TEXTAREA`, `SELECT`, contenteditable) and disabled sharing. |
| `onPointerDown` | Button mode only: `preventDefault` (middle autoscroll, right context menu), track and engage. |
| `onPointerMove`, `onPointerLeave` | Follow / clear on leaving the box. |
| `onContextMenu` | `preventDefault` while right-button activation is enabled. |
| `onVisibility` | Releases when the document becomes hidden. |
| `detach(el)` | Removes the box listeners. |
| Watches | `box` (immediate, `flush: 'post'`) attaches/detaches box listeners; `enabled` releases when sharing turns off. `onScopeDispose` releases and removes window/document listeners. |

The constant values `CURSOR_POINT_SEND_INTERVAL_MS`, `CURSOR_POINT_HEARTBEAT_MS`
and the conversion helpers live in `web/packages/player/src/cursor-point.ts` (out of
scope).

## Toast composables

### `useRoomToast.ts`

The one place the room pages shape transient messages. Exports `useRoomToast()`;
the option types (`RoomToastAction`, `RoomProgressToast`, `RoomToastKind`) are
internal. Calls vue-sonner's `toast` directly; the `Toaster` is mounted in `App.vue`.

| Member | Behaviour |
| --- | --- |
| `event(kind, title, description?)` (internal) | `kind` is `error`, `warning` or `success`. An `error` first goes to `reportUiError('room-toast', ...)`. Then `toast[kind](title, {description})`: an ordinary auto-dismissing toast (sonner's default duration). |
| `error` / `warning` / `success` | Shortcuts for `event`. |
| `progress(key, options)` | One in-progress toast per key: `toast.loading(title, {id: key, description, duration: Infinity, closeButton: false, action})`. The loading type shows a spinning icon and never auto-dismisses. A call with an existing id updates that toast in place (sonner). Registers the key in `owned`. |
| `clearProgress(key)` | Removes the toast with `toast.dismiss(key)` right away. Drops the key from `owned`. |
| `dispose()` | `clearProgress` for every owned key (used on unmount). |

### `useConnectionToast.ts`

Socket status as a toast. Exports `CONNECTION_TOAST_ID = 'room-connection'`,
`FIRST_CONNECT_NOTICE_MS = 1000`, `ConnectionToastOptions` (`label`, default
`'the room'`).

| Member | Behaviour |
| --- | --- |
| `onStatus(status)` | `open`: clears, then `success('Reconnected', 'You are back in <label>.')` only when a connection had already succeeded (`connectedOnce`). `closed`: clears. `reconnecting` **or** any status after a first success: progress toast "Reconnecting..." with "The connection to <label> dropped. Retrying.". First connect: a 1000 ms timer shows "Still connecting to <label>." only if it takes that long. |
| `dispose()` | Clears the progress toast and the timer. |

State: `connectedOnce`, `shown`, `timer` (a single `setTimeout`).

### `useRoomErrorToast.ts`

Exports `describeRoomErrorToast(message)`: `null` for a non-`room:error` frame;
`rate_limited` → "Too many actions; slow down a moment." plus " Try again in Ns."
when `retryAfterMs > 0`; other codes → underscores replaced by spaces, first
letter capitalised, trailing period.

`useRoomActionToast()` returns `(description) => toasts.error('Room error',
description)` for REST failures, so logic modules need not import the UI library.

`useRoomErrorToast(socket, options)` — `options` is `RoomErrorToastOptions`
(`{onRoomMissing?}`) — subscribes to `room:error`, shows
`toasts.error('Room error', description)`, and calls `options.onRoomMissing` when
the code is `room_not_found`. Returns `{dispose}`; the subscription is also
removed on unmount.

### `useBufferingWaitToast.ts`

Buffering wait as a toast. Export `WAIT_TOAST_ID = 'room-wait'`. Options
(`BufferingWaitToastOptions`): `playback()`, `presence()` (id+name list),
`selfUserId()`, `canRelease()`, `onRelease`.

| Member | Behaviour |
| --- | --- |
| `nameOf(userId)` (internal) | Presence name, else the raw id. |
| `shownViewers()` (internal) | Wait viewers; a releaser (owner) sees all, everyone else sees the list without themselves. A wait caused only by oneself therefore shows no toast for non-owners. |
| `waitKey` + watch | Key is `null` when nobody is shown, else `<release\|hold>:<ids>`. A change updates/creates the progress toast "Playback is waiting" with the `waitingText(...)` description and, for releasers, an action "Play anyway" → `onRelease`. Key `null` clears the toast. |
| `stallKey` + watch | Key is `<atMs>:<ids>` from `stallNotice`; a new key shows a warning toast "Playback resumed" with `stallNoticeText(notice, serverNowEstimateMs(), nameOf)` when non-null. Measuring on the room clock keeps a late replay quiet. |

The module returns `void`; the watches live until the owning scope ends.

### `useSponsorBlockToasts.ts`

Exports `SPONSOR_SKIPPING_TOAST_ID = 'sponsorblock-skipping'`,
`SPONSOR_SKIPPED_TOAST_ID = 'sponsorblock-skipped'`,
`SPONSOR_SKIPPED_TOAST_MS = 8000`, `SponsorToastOptions` (`sponsor` ref,
`canControl()`, `send(type)`).

| Member | Behaviour |
| --- | --- |
| `actionFor(type, label)` (internal) | `undefined` for non-controllers; else one sonner action `{label, onClick}` calling `options.send(type)`. |
| `showSkipping(category, startSec)` / `hideSkipping()` | In-progress "Skipping <category>..." toast with a Cancel action; remembers the segment start so the same pending skip does not re-add. |
| `onSponsor(view)` (internal) | New `pending.startSec` → show skipping; no pending → hide. The first view only primes `announcedSkipAt`; a later different `lastSkip.atMs` hides the skipping toast and shows "Skipped <category>" for 8000 ms with an Undo action. |
| `watch(options.sponsor, onSponsor, {immediate: true})` | Runs the above on every sponsor state change. |

These toasts call vue-sonner's `toast` directly (not `useRoomToast`), with
explicit `id`s so they update in place. Returns `void`.
