# Pinia stores

Source files (`web/app/stores/`):

| File | Store id | Role |
| --- | --- | --- |
| `room.ts` | `room` | Store factory: getters and actions (`ensureRoom`, `renameRoom`, `applyToPlayer`), wires the frame handlers below |
| `room-state.ts` | — | The room's reactive state and mutable `RoomClock` (`createRoomState`, `RoomState`) |
| `room-snapshot.ts` | — | `room:snapshot` handler (`createSnapshotEvents`): join reply or late-frame drop, snapshot fields, slug-upgrade id |
| `room-control.ts` | — | `room:control`, `presence:batch` and `session:capabilities` handlers (`createControlEvents`): stale drop, playback apply, seek preview, viewer capability |
| `room-presence.ts` | — | Pure functions: participant parsing, Users-strip view models |
| `room-local-source.ts` | — | Pure functions: viewer capability and local-file source URL |
| `room-pointers.ts` | — | Composable: other viewers' shared pointers with TTL fade |
| `room-seek-preview.ts` | — | Composable: another viewer's live scrub overlay |
| `control-clock.ts` | — | Pure functions: ordering guard for `room:control` frames and room snapshots. Keeps the highest `revision`/`generation` per room instance (`instanceId`); drops older frames and frames of another instance. Only a join reply (the first `room:snapshot` after the socket's join) changes the instance (`acceptJoinReply`) |
| `device-prefs.ts` | `devicePrefs` | Device-local preferences in localStorage |
| `session.ts` | `session` | `GET /api/me` session, seeded into the Pinia Colada cache |
| `my-rooms.ts` | `myRooms` | Owned rooms list and its dialog flag |
| `auth-modal.ts` | `authModal` | Which auth form is open |
| `account-dialog.ts` | `accountDialog` | Account dialog visibility |
| `settings-dialog.ts` | `settingsDialog` | Settings dialog visibility |
| `index.ts` | — | Barrel: re-exports `auth-modal`, `my-rooms`, `room`, `session` (not `device-prefs`; import that path directly) |

## Store dependency graph

Solid arrows are imports; the label names what is used.

```mermaid
flowchart TB
    room["stores/room.ts (room)"]
    presence["stores/room-presence.ts"]
    localSrc["stores/room-local-source.ts"]
    clock["stores/control-clock.ts"]
    seek["stores/room-seek-preview.ts"]
    pointers["stores/room-pointers.ts"]
    prefs["stores/device-prefs.ts (devicePrefs)"]
    session["stores/session.ts (session)"]
    myRooms["stores/my-rooms.ts (myRooms)"]
    authModal["stores/auth-modal.ts"]
    accountDlg["stores/account-dialog.ts"]
    settingsDlg["stores/settings-dialog.ts"]

    room --> state["room-state.ts"]
    room --> snapshot["room-snapshot.ts"]
    room --> control["room-control.ts"]
    room --> presence
    room --> localSrc
    room --> clock
    room --> seek
    room -->|"unwrapPayload, parseSnapshotItems, snapshotDisplayNames"| playlist["composables/usePlaylist.ts"]
    room -->|"parseActionLog"| logParse["composables/actionLogParse.ts"]
    room -->|"decideSyncAction, toRoomPlayback, toSeekPreview"| playerSync["player/sync.ts"]
    room -->|"serverNowEstimateMs, getLastRttMs"| serverClock["player/server-clock.ts"]
    room -->|"parseSponsorSettings, parseSponsorPlayback, visibleSponsorMarks"| sponsor["player/sponsorblock.ts"]
    room -->|"advanceTargetForEnded"| advance["player/advance.ts"]
    room -->|"isRemoteSeekActive"| pSync2["player/playback-sync.ts"]
    room -->|"playerLog"| plog["player/playerLog.ts"]
    room -->|"logRoomJoin, logSnapshotReceived, logSyncDecision, logSyncSkipped"| events["telemetry/events.ts"]

    seek -->|"formatMs"| presence
    pointers -->|"toRemotePointers, pointerOpacity"| cursor["player/cursor-point.ts"]
    pointers --> serverClock

    session -->|"api.me.getMe"| api["api/index.ts"]
    session -->|"queryKeys"| queries["api/queries.ts"]
    myRooms -->|"listMyRooms"| http["api/http/index.ts"]
    myRooms --> queries

    prefs --> vueuse["@vueuse/core useLocalStorage"]
    authModal --> pinia["pinia"]
    accountDlg --> pinia
    settingsDlg --> pinia
```

`room.ts` has no import of any other Pinia store. `room-seek-preview.ts` is a
composable whose refs are created inside `useRoomStore`, so `resetRoom()` can
drop the overlay. `room-pointers.ts` is a composable created by
`useRoomFeed` (not by the store) and takes `selfUid`/`seekerNames` from the store.

## `room` store (`web/app/stores/room.ts`)

`useRoomStore = defineStore('room', () => ...)` — a setup store. It is the page's
`ClientRoomState`. The state is built in `room-state.ts`; the snapshot, control
and presence handlers are built in `room-snapshot.ts` and `room-control.ts` from
the state they touch (they never import the store factory). Player-sync math is
delegated to `web/app/player/*`.

### State (refs)

| Ref | Type | Meaning |
| --- | --- | --- |
| `activeRoomId` | `string \| null` | Room this state belongs to; `ensureRoom` resets state when it changes. |
| `snapshotItems` | `PlaylistSnapshotItem[] \| null` | Playlist from the latest snapshot (`null` until one arrives). |
| `actionLogEntries` | `ActionLogEntry[]` | Action log from the latest snapshot, newest first. |
| `playback` | `RoomPlayback \| null` | Shared playback anchor from the latest applied `room:control`. |
| `presenceEntries` | `PresenceEntry[] \| null` | Raw batch entries; `null` until the room's first `presence:batch` (reset to `null` on a room change). |
| `participantInfo` | `ParticipantInfo` (`Map<userId, {name, role}>`) | Names/roles from the snapshot. |
| `seekPreview`, `seekPreviewText`, `clearSeekPreview`, `showSeekPreview` | from `useSeekPreview()` | Another viewer's live scrub overlay and its 5 s timer. |
| `seekerNames` | `Map<string, string>` | Display names keyed by user id (snapshot). |
| `selfUid` | `string \| null` | Own user id (set by the page). |
| `fallbackItems` | `PlaylistSnapshotItem[]` | Shell rows shown until the first snapshot. |
| `viewerCapability` | `ViewerCapability \| null` | `viewerToken` + `userId` for local-file range URLs; cleared on reset. |
| `youtubeIframe` | `boolean` | Effective YouTube-IFrame flag from the snapshot. |
| `youtubeIframeOverride` | `boolean \| null` | Raw per-room override (`null` = server default). |
| `displayName` | `string \| null` | Room display name (`null` = show the slug). |
| `sponsorSettings` | `SponsorBlockSettings` | From the snapshot; defaults to `DEFAULT_SPONSOR_SETTINGS`. |
| `sponsor` | `SponsorPlaybackView \| null` | Skip state (pending/last skip) from `room:control`. |

Two non-reactive locals live in the store closure:

- `joinLoggedFor: string | null` — room the accepted-join log was emitted for.
- `controlClock: ControlClock` — highest generation/live revision applied.

### Getters (computeds)

| Getter | Purpose | Notes |
| --- | --- | --- |
| `panelItems` | Playlist rows for the panel. | `snapshotItems` when present, else `fallbackItems`. |
| `currentItem` | The playing row. | `snapshotItems?.[0] ?? null` (the playlist is a queue). |
| `currentName` | Label for the current item. | `currentItem.name`, else `fallbackItems[0].name`, else `'Nothing queued'`. |
| `advanceOnEndedId` | Item id to advance after end-of-media, or `null`. | `null` before a snapshot; otherwise `advanceTargetForEnded(items, currentItem?.id ?? '')`. |
| `currentSrc` | Player source URL. | `''` when no item/URL; `playableUrl ?? sourceUrl` through `buildLocalSource(playable, viewerCapability)`; `''` when that returns `null`. |
| `presenceUsers` | Users-strip cards. | `buildPresenceUsers(presenceEntries ?? [], participantInfo, selfUid)`. |
| `presenceLoaded` | `boolean` | `presenceEntries !== null`: this room's first presence batch has arrived. |
| `isHls` | Whether `currentSrc` looks like HLS. | `/\.m3u8(?:[?#]\|$)/i`. |
| `roomRate` | Playback rate. | `playback?.playbackRate ?? 1`. |
| `sponsorMarks` | Overlay marks for the current item. | `visibleSponsorMarks(currentItem?.sponsorSegments ?? [], sponsorSettings)`. |

### Actions

| Action | Inputs | Output | Purpose and side effects |
| --- | --- | --- | --- |
| `applyToPlayer(player)` | `RoomPlayerApi \| null` | `void` | Pushes the room state onto the player. Returns when player or `playback` is null. Reads `player.getLocalState()`; when null logs `logSyncSkipped('no-local-state', roomId)`. Otherwise `decideSyncAction(local, playback, serverNowEstimateMs(), getLastRttMs())`, logs `logSyncDecision`, logs `playerLog('sync','decide', ...)`, and calls `player.applyActions(decision.actions)` only when non-empty. |
| `resetRoom()` | — | `void` | Clears every ref above (`snapshotItems`, `actionLogEntries`, `playback`, IFrame flags, `displayName`, sponsor settings/state, presence, `participantInfo`, seek preview, `seekerNames`, `selfUid`, `fallbackItems`, `viewerCapability`), resets `activeRoomId`, `joinLoggedFor`, `controlClock`. |
| `ensureRoom(roomId)` | `string` | `void` | `resetRoom()` then `activeRoomId = roomId` when the id differs; otherwise no-op. Caller: `useRoomFeed`'s watcher on the route id. |
| `setSelfUid(uid)` | `string \| null` | `void` | Sets `selfUid`. |
| `setFallbackItems(items)` | `PlaylistSnapshotItem[]` | `void` | Sets `fallbackItems`. |
| `onSnapshot(message)` | `WireMessage` | `string \| null` — the snapshot's `roomId` | The `room:snapshot` handler. See below. |
| `onControl(message, player)` | `WireMessage`, `RoomPlayerApi \| null` | `void` | The `room:control` handler. See below. |
| `onPresence(message)` | `WireMessage` | `void` | Casts to `PresenceBatchBody`; `entries ?? []`; sets `presenceEntries`. |
| `onCapabilities(message)` | `WireMessage` | `void` | `parseViewerCapability(unwrapPayload(message))`; stores it when non-null (join mint and `viewer:remint` rotations). |
| `onPlayerReady(player)` | `RoomPlayerApi \| null` | `void` | `applyToPlayer(player)`; called by the page when the player reports ready. |

#### `onSnapshot` in order

1. `frame = unwrapPayload(message)` (accepts nested `payload` and flat frames).
2. `controlClock = advanceControlClock(controlClock, frame, true)` — baseline:
   the snapshot replaces both counters.
3. `snapshotItems = parseSnapshotItems(frame)`,
   `actionLogEntries = parseActionLog(frame)`,
   `seekerNames = snapshotDisplayNames(frame)`,
   `participantInfo = readParticipants(frame)`.
4. `youtubeIframe` when the frame carries a boolean; `youtubeIframeOverride`
   when it is `null` or boolean.
5. `displayName` = trimmed non-empty string, else `null`.
6. `sponsorSettings = parseSponsorSettings(frame.sponsorBlock) ??
   DEFAULT_SPONSOR_SETTINGS`; `sponsor = parseSponsorPlayback(frame.sponsor)`.
7. Telemetry: `logSnapshotReceived(participants, items, roomId)`; the first
   snapshot per room also logs `logRoomJoin('accepted', undefined, roomId)`
   (guarded by `joinLoggedFor`).
8. Returns `frame.roomId` when it is a non-empty string, else `null`.

#### `onControl` in order

1. `parsed = toRoomPlayback(message)`; `null` → return.
2. `isStaleControl(controlClock, message)` → `playerLog('control',
   'stale-dropped', {generation, revision, applied})` and return.
3. `controlClock = advanceControlClock(controlClock, message, false)` (moves
   forward only); `playerLog('control','received', {room: parsed})`.
4. `playback = parsed`; `sponsor = parseSponsorPlayback(message.sponsor)`
   (absent means none now).
5. Seek preview: `toSeekPreview(message)`; when a preview exists and
   `isRemoteSeekActive(preview, selfUid)` it is shown as
   `{userId, name, targetMs}` where `name` is `seekerNames[userId]`, else the
   user id, else `'Someone'`. When no preview exists but
   `message.seekPreview` is an object with `active === false`, the overlay is
   cleared (other frames leave it to the 5 s timer).
6. `applyToPlayer(player)`.

### Interaction with the feed facade

`web/app/composables/useRoomFeed.ts` wraps these actions for the page: it calls
`setSelfUid`/`setFallbackItems` before `onSnapshot`, calls `onControl` and then
feeds `message.pointers` to `useRemotePointers`, and re-applies sync on
`session:clock` ticks. See [composables-room.md](composables-room.md).

## `room-presence.ts` (pure helpers)

| Symbol | Purpose | Inputs | Output |
| --- | --- | --- | --- |
| `PresenceUser` (interface) | One Users-strip card. | — | fields: `userId`, `name`, `positionMs`, `paused`, `loading`, `error`, `role`, `isSelf`, `updatedAt` |
| `ParticipantInfo` (type) | `Map<string, {name: string; role: string \| null}>`. | — | — |
| `formatMs(ms)` | `m:ss`, or `'--:--'` for non-finite/negative input. | `number` | `string` |
| `readParticipants(frame)` | Build `ParticipantInfo` from `frame.participants`, accepting an id-keyed map or an array (array entries need a `userId`). Only entries with a non-empty `username` are kept. | `WireMessage` | `ParticipantInfo` |
| `buildPresenceUsers(entries, info, selfUid)` | Join presence entries with snapshot names/roles into cards. | `BatchEntry[]`, `ParticipantInfo`, `string \| null` | `PresenceUser[]` |
| `presenceLine(entry, names)` | `"<name> • <state> m:ss"`; state is `error`, `loading`, `paused`, else `playing`. | `PresenceEntry`, `Map<string,string>` | `string` |

Internal helpers:

| Helper | Purpose |
| --- | --- |
| `asStringRecord(value)` | Object cast, `null` for non-objects. |
| `asParticipantString(value)` | Non-empty string or `null`. |
| `BatchEntry` (type) | `PresenceEntry` plus the optional flat fields and a nested `presence` object, for mixed deploys. |
| `presenceRecord(entry)` | Spreads the entry, then the nested `presence` object on top, so nested values win. |
| `entryError(entry)` | Non-empty string `error` or `null`. |
| `entryPositionMs(entry)` | `currentTimeMs` when numeric, else `NaN` (renders `--:--`). |
| `entryPaused(entry)` / `entryLoading(entry)` | Strict `=== true`. |
| `entryUpdatedAt(entry)` | Numeric `updatedAt > 0`, else `null` (`0` means "no heartbeat yet"). |
| `entryName(entry, detail)` | Entry `username`, else snapshot name, else raw user id. |

## `control-clock.ts` (ordering guard)

| Symbol | Purpose | Inputs | Output |
| --- | --- | --- | --- |
| `ControlClock` (interface) | `{ instanceId: string \| null; generation: number \| null; revision: number \| null }`. | — | — |
| `emptyControlClock()` | Fresh clock with both counters `null`. | — | `ControlClock` |
| `isStaleControl(clock, frame)` | True when a counter the frame carries is **lower** than the clock's. Absent counters (`null`) never make a frame stale. | `ControlClock`, `WireMessage` | `boolean` |
| `advanceControlClock(clock, frame, baseline)` | With `baseline` (snapshot) or a `null` current value, the frame's counter replaces it; otherwise `Math.max(current, next)`. Absent counters keep the current value. | `ControlClock`, `WireMessage`, `boolean` | new `ControlClock` |

Internals: `field(frame, key)` returns a numeric counter or `null`;
`pick(current, next, baseline)` implements the replacement/`max` rule. The clock
is not reactive: it is a plain object inside the store closure.

## `room-local-source.ts` (viewer capability)

| Symbol | Purpose | Inputs | Output |
| --- | --- | --- | --- |
| `ViewerCapability` (interface) | `{ token: string; uid: string }`, stored raw, never guessed. | — | — |
| `parseViewerCapability(frame)` | Requires non-empty string `viewerToken` **and** `userId`; else `null`. | `WireMessage` | `ViewerCapability \| null` |
| `buildLocalSource(path, capability)` | Non-local paths (`/api/media/local/...` prefix absent) pass through unchanged. A local path without a capability returns `''` (never a guess). Otherwise appends `vt=<token>&uid=<uid>` with `encodeURIComponent`, using `&` when the path already has `?`. | `string`, `ViewerCapability \| null` | `string \| null` |

The store's `currentSrc` maps a `null` result to `''`, so a local item without a
minted capability plays nothing until `session:capabilities` arrives.

## `room-pointers.ts` (`useRemotePointers`)

Feeds the remote pointer overlay from `room:control.pointers`. The list
re-evaluates on a 250 ms tick while any pointer is alive, so a pointer fades out
at its TTL without a new frame.

| Symbol | Purpose |
| --- | --- |
| `RemotePointerView` (interface) | `RemotePointer` plus `name: string` and `opacity: number`. |
| `useRemotePointers(selfUid, names)` | Returns `{ set, clear, views }`. |

Returned members:

| Member | Inputs | Output | Side effects |
| --- | --- | --- | --- |
| `set(frame)` | `unknown` (`room:control.pointers`) | `void` | `raw = toRemotePointers(frame)`; starts the 250 ms interval when non-empty, stops it when empty. |
| `clear()` | — | `void` | `set(undefined)`. |
| `views` | — | `ComputedRef<RemotePointerView[]>` | Skips the local user, skips `opacity <= 0`, reads `tick` to re-evaluate, names via `names` then user id then `'Someone'`. |

Internals: `POINTER_TICK_MS = 250`; `stopTimer()`; `startTimer()` — every tick
increments `tick` and stops the interval once
`raw.every(p => pointerOpacity(p.updatedAt, serverNowEstimateMs()) <= 0)`;
`onScopeDispose(stopTimer)`.

## `room-seek-preview.ts` (`useSeekPreview`)

| Symbol | Purpose |
| --- | --- |
| `ActiveSeekPreview` (interface) | `{ userId: string; name: string; targetMs: number }`. |
| `useSeekPreview()` | Returns `{ seekPreview, seekPreviewText, clearSeekPreview, showSeekPreview }`. |

| Member | Behaviour |
| --- | --- |
| `seekPreview` | `Ref<ActiveSeekPreview \| null>`. |
| `clearSeekPreview()` | Nulls the ref and clears the timer. |
| `showSeekPreview(preview)` | Clears any timer, sets the ref, arms a 5000 ms timer (`SEEK_PREVIEW_DISPLAY_MS`) that nulls it. Each active preview re-arms the timer. |
| `seekPreviewText` | `` `${name} is seeking to ${formatMs(targetMs)}` `` or `null`. |

The timer is `window.setTimeout`; it is not cleared on scope dispose, only by
`clearSeekPreview`/`showSeekPreview` and by the store's `resetRoom`.

## `device-prefs` store (`web/app/stores/device-prefs.ts`)

`useDevicePrefsStore = defineStore('devicePrefs', () => ...)`. localStorage only,
no server field. One instance is shared by the Settings
dialog and the room page, so a change applies without a reload. Every entry uses
`useLocalStorage` with: custom `serializer`, `writeDefaults: false`,
`listenToStorageChanges: true`, `flush: 'sync'`, and `onError` logging with
`console.error`. Another tab's change arrives as a storage event and is read through
the same serializer as a stored value, so it is validated the same way.
The store never writes on mount; it writes only when a setter runs. Invalid
stored values are read through the parse functions below and fall back to the
default instead of throwing.

### Exported keys, defaults, parsers

| Key constant | localStorage key | Default | Parser | Rule |
| --- | --- | --- | --- | --- |
| `MOBILE_ROOM_LAYOUT_KEY` | `bakawatch.mobileRoomLayout` | `'sheet'` (`DEFAULT_MOBILE_ROOM_LAYOUT`) | `parseMobileRoomLayout(stored)` | Only `'panel'` selects the panel; anything else is `'sheet'`. |
| `PLAYER_VOLUME_KEY` | `bakawatch.playerVolume` | `1` (`DEFAULT_PLAYER_VOLUME`) | `parsePlayerVolume(stored)` | Finite number in `0..1`; `null`/blank/out-of-range → `1`. |
| `PLAYER_MUTED_KEY` | `bakawatch.playerMuted` | `false` | `parsePlayerMuted(stored)` | Only the exact string `'true'` is muted. |
| `AMBIENT_LIGHT_KEY` | `bakawatch.ambientLight` | `true` (`DEFAULT_AMBIENT_LIGHT`) | `parseAmbientLight(stored)` | Only `'off'` turns it off. |
| `SUBTITLES_ENABLED_KEY` | `bakawatch.subtitlesEnabled` | `null` | `parseSubtitleEnabled(stored)` | `'on'`/`'off'`; anything else → `null` ("no choice yet"). |
| `SUBTITLE_LANGUAGE_KEY` | `bakawatch.subtitleLanguage` | `null` | `parseSubtitleLanguage(stored)` | Trimmed; empty or longer than 64 chars → `null`. |
| `SUBTITLE_INDEX_KEY` | `bakawatch.subtitleIndex` | `null` | integer parse | Place of the last picked track among the tracks of its language; a non-negative integer, else `null`. With several tracks in that language, the same place is restored on the next item. |
| `AUDIO_LANGUAGE_KEY` | `bakawatch.audioLanguage` | `null` | `parseSubtitleLanguage(stored)` | Language of the last audio rendition picked; the next item with that language plays its rendition. |
| `POINTER_ACTIVATION_KEY` | `bakawatch.pointerActivation` | `'right'` (`DEFAULT_POINTER_ACTIVATION`) | `parsePointerActivation(stored)` | `'middle'`/`'key'` read as themselves; else `'right'`. |
| `POINTER_KEY_KEY` | `bakawatch.pointerKey` | `'KeyP'` (`DEFAULT_POINTER_KEY`) | `parsePointerKey(stored)` | Trimmed; empty or longer than 32 chars → `'KeyP'`. |
| `POINTER_SHARING_KEY` | `bakawatch.pointerSharing` | `true` | `parsePointerSharing(stored)` | Only `'off'` disables sharing. |

Write formats: layout/activation/key are written raw; volume as `String(value)`;
muted as `'true'`/`'false'`; ambient and pointer sharing as `'on'`/`'off'`;
subtitles enabled and language as the value or `''` when null.

Exported types: `MobileRoomLayout = 'sheet' | 'panel'`,
`SubtitleEnabled = 'on' | 'off'`, `PointerActivation = 'right' | 'middle' |
'key'`. Internal constant `MAX_SUBTITLE_LANGUAGE_CHARS = 64`,
`MAX_POINTER_KEY_CHARS = 32`.

### Store members

| Member | Kind | Purpose / side effect |
| --- | --- | --- |
| `mobileRoomLayout` | getter | Stored layout. |
| `setMobileRoomLayout(layout)` | action | Writes localStorage. |
| `playerVolume` | getter | `0..1`. |
| `playerMuted` | getter | `boolean`. |
| `setPlayerVolume(volume)` | action | Clamps to `[0, 1]` then writes. |
| `setPlayerMuted(muted)` | action | Writes. |
| `ambientLight` / `setAmbientLight(enabled)` | getter / action | Glow on/off; writes `'on'`/`'off'`. |
| `subtitlesEnabled` / `setSubtitlesEnabled(enabled)` | getter / action | Three-state: `'on'`, `'off'`, `null`. |
| `subtitleLanguage` / `setSubtitleLanguage(language)` | getter / action | Parser applied on write, so an empty/oversized value stores `''`. |
| `pointerActivation` / `setPointerActivation(a)` | getter / action | `cursor:point` activation. |
| `pointerKey` / `setPointerKey(code)` | getter / action | `KeyboardEvent.code`, parsed on write. |
| `pointerSharing` / `setPointerSharing(enabled)` | getter / action | Whether this device shares a pointer. |

## `session` store (`web/app/stores/session.ts`)

| Symbol | Purpose |
| --- | --- |
| `Session` (interface) | `MeResponse` plus `status: 'anonymous' \| 'logged-in'`. |
| `useSessionStore()` | Returns `{ session, known, fetchMe, applyMe, ensureKnown }`. |

| Member | Inputs | Output | Side effects |
| --- | --- | --- | --- |
| `session` | — | `Ref<Session>`; starts as the anonymous placeholder | — |
| `known` | — | `Ref<boolean>`; becomes `true` after the first `GET /api/me` answers or fails | — |
| `fetchMe()` | — | `Promise<Session>`; **rejects** when the HTTP call fails (the `finally` only sets `known`) | `GET /api/me`; `useQueryCache().setQueryData([...queryKeys.me], me)`; updates `session` |
| `applyMe(me)` | `MeResponse` | `Session` | Seeds the `['me']` cache entry, sets `session` and `known = true` |
| `ensureKnown()` | — | `Promise<void>`; resolves once known, and **swallows** load failures | Memoised in `initial`, so concurrent callers share one `fetchMe` |

Internals: `toSession(me)` adds `status` from `me.userId === null`;
`anonymousSession()` builds the placeholder (`canCreateRooms: true`,
`canChooseSlug: false`, empty `loginMethods`, `role: null`). Because the
placeholder says `canCreateRooms: true`, the landing page does not block on the
session before offering room creation.

## `my-rooms` store (`web/app/stores/my-rooms.ts`)

`useMyRoomsStore = defineStore('myRooms', () => ...)`.

| Member | Kind | Purpose / side effect |
| --- | --- | --- |
| `myRoomsQuery` (internal) | `useQuery` | Key `['me','rooms']`, query `listMyRooms()`, `enabled: false` (lazy: mounting never fetches). |
| `rooms` | getter | `data ?? []`. |
| `loading` | getter | `isLoading`. |
| `error` | getter | `null`, or the error message, or `'Could not load rooms.'` for non-`Error` throws. |
| `load()` | action | Returns early while loading; otherwise `await refetch()`. HTTP call: `GET /api/me/rooms`. |
| `open` | ref | Dialog visibility. |
| `show()` | action | `open = true` and fire-and-forget `load()`. |

## Dialog stores

| Store | Members | Notes |
| --- | --- | --- |
| `useAuthModalStore` (`authModal`) | `open: Ref<boolean>`, `mode: Ref<AuthMode>`, `afterLogin: Ref<string \| null>`, `openLogin(target?)`, `openRegister()`, `close()`, `setMode(next)`, `takeAfterLogin()` | `AuthMode = 'login' \| 'register'`. Header buttons and the auth guard (`openLogin(fullPath)`) open it. `takeAfterLogin()` returns the remembered page once; `close()` clears it. No other side effects. |
| `useAccountDialogStore` (`accountDialog`) | `open: Ref<boolean>`, `show()`, `close()` | Opened by the header profile item and by the `/account` route guard; closing only hides it (routing belongs to the opener). |
| `useSettingsDialogStore` (`settingsDialog`) | `open: Ref<boolean>`, `show()`, `close()` | Opened by the account menu and the anonymous gear. |

## Reactivity and lifetime notes

- `room` state is per Pinia instance, i.e. app-wide, not per page. It is reset
  by `ensureRoom` when the route id changes and by `useRoomFeed`'s
  `onBeforeUnmount` (see [composables-room.md](composables-room.md)).
- `controlClock` and `joinLoggedFor` are plain closure variables: they reset with
  the store only when `resetRoom()` runs.
- `devicePrefs` reads happen at store creation (`initOnMounted` is not used
  here), so a same-tab change is visible immediately through the shared refs.
  Cross-tab changes are not listened for.
