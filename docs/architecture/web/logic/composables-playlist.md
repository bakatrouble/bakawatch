# Playlist and action-log composables

Source files in `web/src/composables/`:

- `usePlaylist.ts` — playlist controller (preview round-trip over the socket,
  mutations over REST, dialog state).
- `playlistMessages.ts` — pure parsing of snapshot rows, preview results and
  `room:error` text.
- `playlistImport.ts` — playlist-link detection and checkbox state.
- `playlistDrag.ts` — thumbnails, pinned current row, pointer-driven reorder.
- `useActionLog.ts` — action-log controller (reads the store).
- `actionLogParse.ts` — pure action-log parsing and time formatting.
- `actionLogLabel.ts` — English labels for action codes.

## Data flow

```mermaid
flowchart LR
    subgraph S2C["server frames"]
        P["playlist:preview:result"]
        E["room:error"]
    end
    P --> UP["usePlaylist.onPreviewResult"]
    E --> UE["usePlaylist.onRoomError"]
    UP --> PS["preview / previewPending"]
    UE --> PE["previewError"]

    R["REST add/remove/move/retry/import"] --> API["api/http/playlist.ts"]
    API --> SRV["server"]
    SRV -->|"fans out room:snapshot"| ST["room store snapshotItems"]
    ST --> ROWS["panel rows"]
```

The REST answers are deliberately ignored for rendering: after every mutation
the server fans out `room:snapshot`, and the room page's snapshot subscription
stays the source of truth.

## `usePlaylist.ts`

```ts
usePlaylist(socket: RoomSocket, getRoomId: () => string,
            notifyFailure: (description: string) => void)
```

Re-exports the types and functions of `playlistMessages.ts` (see below) so
call sites import from one module.

### Returned state

| Ref | Type | Meaning |
| --- | --- | --- |
| `preview` | `PlaylistPreviewState \| null` | Last preview result. |
| `previewPending` | `boolean` | A `playlist:preview` round-trip is in flight. |
| `previewError` | `string` | Inline error (empty when none). |
| `importResult` | `PlaylistImportResult \| null` | Per-entry outcome of the last import. |
| `importPending` | `boolean` | Import request in flight. |
| `importError` | `string` | Import failure text. |
| `addError` | `string` | Inline refusal of the single-URL add form (other row actions use `notifyFailure`). |

### Returned functions

| Function | Inputs | Output | Side effects |
| --- | --- | --- | --- |
| `requestPreview(url)` | `string` | `boolean` | Rejects blank input (`false`). Resets `previewError`, `importResult`, `importError`; sets `previewPending`; sends `playlist:preview {url: trimmed}`. If the send fails: `previewPending = false`, `previewError = 'Not connected.'`, `false`. |
| `confirmImport(previewId, entryIds)` | `string`, `string[]` | `Promise<boolean>` | Rejects an empty preview id or an empty selection. `POST /api/rooms/{id}/playlist/import`. On success maps `outcome.added[].itemId` to `added`, copies `skipped`/`failed` into `importResult`, clears `importError`, `importPending = false`, returns `true`. On error: `importError` = `ApiError.message` or `'Import failed.'`, `null` result stays, returns `false`. |
| `clearPreview()` | — | `void` | Drops preview, pending flags, errors and result, so the next Add Media starts clean. |
| `addUrl(url)` | `string` | `Promise<boolean>` | Rejects blank input. `POST /api/rooms/{id}/playlist/items {url}`. `playlist-preview-required` → calls `requestPreview(url)` and returns `false` (a series/season link opens the import dialog); any other `ApiError` → `addError = message`; non-`ApiError` → `'Something went wrong.'`. |
| `addLocalFile(local)` | `{localMediaId, name, mimeType, sizeBytes, durationSeconds?}` | `Promise<boolean>` | `POST /api/rooms/{id}/playlist/items/local`; failure goes to `notifyFailure`. |
| `advanceItem(itemId, reason)` | `string`, `'skip' \| 'ended'` | `boolean` | Rejects an empty id or an unknown reason. WS `playlist:advance {itemId, reason}`. This is the only way the playing item switches (row clicks must not select; the server rejects `playlist:select` with `selection_locked`). |
| `moveItem(itemId, to)` | `string`, `number` | `Promise<boolean>` | Rejects empty id / non-integer / negative index. `POST /api/rooms/{id}/playlist/items/{itemId}/move {toIndex}`; failure → `notifyFailure`. |
| `removeItem(itemId)` | `string` | `Promise<boolean>` | `DELETE …/playlist/items/{itemId}`; failure → `notifyFailure`. |
| `retryItem(itemId)` | `string` | `Promise<boolean>` | `POST …/playlist/items/{itemId}/retry`; failure → `notifyFailure`. |
| `dispose()` | — | `void` | Unsubscribes the two socket handlers (also called by `onUnmounted`). |

### Internal functions and state

| Name | Purpose |
| --- | --- |
| `send(type, fields)` | `socket.send({type, roomId: getRoomId(), ...fields})`; returns the boolean. |
| `failureText(error)` | `ApiError.message` when it is an `ApiError`, else `'Something went wrong.'`. |
| `reportFailure(error)` | `notifyFailure(failureText(error))`. |
| `onPreviewResult(message)` | Parses with `parsePlaylistPreview`; ignores unparsable frames. On success sets `preview`, clears `previewError`, `importResult` and `importError`, and sets `previewPending = false`. |
| `onRoomError(message)` | Only acts while `previewPending`; attributes the error to the preview round-trip: `previewError = parseRoomErrorText(message) ?? 'room-error'`, `previewPending = false`. Other errors still reach the room page's own `room:error` subscription. |
| `offPreview`, `offError` | Unsubscribe handles for `playlist:preview:result` and `room:error`. |

The composable has no timers and no persistence. It exports
`PlaylistController = ReturnType<typeof usePlaylist>` for the page's props.

## `playlistMessages.ts`

Pure readers; no Vue, no socket.

### Types

| Type | Fields / shape |
| --- | --- |
| `PlaylistPreviewEntry` | `entryId`, `index`, `title`, `durationSeconds: number \| null`, `isLive`, `duplicate`, `unavailable: string \| null`, `thumbnailUrl: string \| null`. |
| `PlaylistPreviewState` | `previewId`, `entries`, `truncated`, `totalCount: number \| null` (null when an older server omits it). |
| `PlaylistImportIssue` | `{entryId, reason}`. |
| `PlaylistImportResult` | `{added: string[]; skipped: PlaylistImportIssue[]; failed: PlaylistImportIssue[]}`. |
| `PlaylistSnapshotItem` | `id`, `name`, `ingestStatus`, `ingestError`, `isLive`, `sourceUrl`, `playableUrl`, `thumbnailUrl`, `author`, `mimeType` (from the `localMimeType` extra), `chapters`, `sponsorSegments` (without room modes). |
| `PlaylistRowView` | `{label, statusKind: 'ready'\|'resolving'\|'error'\|'unknown', statusText, showThumbnail, showDuration}`. |
| `PlaylistRowInput` | Optional `name`, `ingestStatus`, `ingestError`, `sourceUrl`, `playableUrl`. |

### Functions

| Function | Inputs | Output | Purpose |
| --- | --- | --- | --- |
| `messagePayload(message)` | `WireMessage` | `Record<string, unknown> \| null` | The inline `payload` object when present. |
| `unwrapPayload(message)` | `WireMessage` | `WireMessage` | `{...message, ...payload}` so readers accept nested and flat frames. Used widely outside this module (room store, security, local share, preferences, join password, connection). |
| `parsePlaylistPreview(message)` | `WireMessage` | `PlaylistPreviewState \| null` | Requires `type === 'playlist:preview:result'`, a string `previewId` and an `entries` array. Drops malformed entries; `index` falls back to the entry position (floored); `truncated` is strict `=== true`. |
| `parseSnapshotItem(raw)` | `unknown` | `PlaylistSnapshotItem \| null` | Requires a string `id`. Missing strings become `''`; absent extras become `null`; `chapters`/`sponsorSegments` go through `parseChapters`/`parseSponsorSegments` (`player/chapters.ts`, `player/sponsorblock.ts`). |
| `parseSnapshotItems(frame)` | `WireMessage` (unwrapped) | `PlaylistSnapshotItem[]` | Reads `frame.playlist` when it is an array, else `frame.state.playlist`; drops malformed rows. |
| `parseRoomErrorText(message)` | `WireMessage` | `string \| null` | `null` unless `room:error`. Text is `"<code>: <reason>"` when a `reason`/`message` exists, else the code (default `'room-error'`). |
| `snapshotDisplayNames(frame)` | `WireMessage` | `Map<string, string>` | Display names keyed by user id from `frame.participants`, accepting an array (needs `userId` and `username`) or an id-keyed map. |
| `describePlaylistRow(item)` | `PlaylistRowInput \| null \| undefined` | `PlaylistRowView` | Label falls back name → source URL → playable URL → `''`. `ready`: text `'ready'`, thumbnail and duration shown. `resolving`: `'Resolving…'`, both hidden. `error`: ingest error text or `'error'`, both hidden. Anything else: the status string or `'unknown'`, both hidden. |

Internals: `asRecord`, `asString`, `asFiniteNumber` (defensive coercions);
`parsePreviewEntry(raw, fallbackIndex)`; `nonBlank(value)` (trimmed string or
`null`).

## `playlistImport.ts`

| Symbol | Purpose |
| --- | --- |
| `ImportableEntry` | `{entryId, duplicate, unavailable: string \| null}`. |
| `isPlaylistLink(raw)` | Trimmed http(s) URL containing a non-empty `list` query parameter → `true`. Blank, unparsable and non-http(s) input → `false`. There is no host allowlist; the server decides what it can enumerate. |
| `selectableEntryIds(entries)` | Ids of entries that are not duplicates and have `unavailable === null` (the default selection of a fresh preview). |
| `toggleSelected(selected, entryId, checked)` | Pure add (deduped) or remove; returns a new array. |

## `playlistDrag.ts`

Rows for the playlist panel: thumbnails, the pinned current item, and
pointer-driven reorder with a FLIP slide for the other rows.

### Exports

| Symbol | Purpose |
| --- | --- |
| `thumbnailFor(sourceUrl)` | YouTube thumbnail `https://i.ytimg.com/vi/<id>/mqdefault.jpg` when `extractYouTubeVideoId` finds an id, else `null`. |
| `ThumbnailItem` | `{thumbnailUrl?, sourceUrl?}`. |
| `thumbnailForItem(item)` | Server `thumbnailUrl` when it is a non-blank string, else `thumbnailFor(sourceUrl)`. |
| `PlaylistRow<T>` | `{item: T; index: number}`. |
| `usePlaylistDrag(options)` | `options = {canMutate, items, moveItem}`; returns `{rows, dragId, canDrag, bindRow, onPointerDown}`. |

Constants (internal): `DRAG_THRESHOLD_PX = 4`, `SLIDE_MS = 200`,
`INTERACTIVE = 'button, a, input, textarea, select'`.

### Returned members

| Member | Type | Behaviour |
| --- | --- | --- |
| `rows` | `ComputedRef<PlaylistRow<T>[]>` | Displayed order: the optimistic `dragOrder` (or the live item ids), mapped to live items, with the pinned item (index 0) first. |
| `dragId` | `Ref<string \| null>` | Id of the row being dragged. |
| `canDrag(index)` | function | `canMutate() && index !== 0` (the head is the playing item and is not draggable). |
| `bindRow(id, el)` | function | Registers/unregisters a row element (template ref callback). |
| `onPointerDown(event, id, index)` | function | Ignores non-left buttons, existing drags, non-draggable rows and events on interactive elements; records `{id, startY}` as pending. |

### Internal functions

| Function | Purpose |
| --- | --- |
| `snapshotIds()` | Live item ids in server order. |
| `pinnedId()` | First live item id. |
| `watch(snapshotIds().join('\n'))` | Clears `dragOrder` when the server order changes and no drag is active (drops the optimistic order after confirmation). |
| `onPointerMove(event)` | Below the 4 px threshold: nothing. Crossing it begins the drag; then places the row and retargets. Registered on `window`. |
| `beginDrag(id, startY)` | Records the start order, sets `dragId`, keeps the element, disables its transition, raises `zIndex`, and sets `document.body.style.userSelect = 'none'`. |
| `placeDragged(clientY)` | Keeps the row under the pointer on the vertical rail, subtracting layout shift; clamps between the top of the first non-pinned row and the bottom of the last, so a transform never extends the scroll area. Writes `transform`. |
| `retarget()` | Computes the insertion index from the dragged row's centre against the other rows' edges (a row that started below moves above once the centre reaches its top; one that started above moves below once the centre passes its bottom), keeps index ≥ 1 when the head is pinned, and calls `reorderTo` when it differs. |
| `reorderTo(id, others, desired)` | Records `getBoundingClientRect().top` for every row, splices the dragged id into the optimistic order, then after `nextTick()` calls `slideOthers` and `placeDragged`. |
| `slideOthers(before, id)` | FLIP: for every other row, measure the new top, apply a compensating `translateY`, force layout, then transition to `transform` over 200 ms. |
| `onPointerUp()` | Clears pending; on a real drag: restores `userSelect`, animates the dragged row back into its slot (transition cleared on `transitionend`), then sends at most one move: `options.moveItem(id, to)` when the index changed, else clears `dragOrder`. Registered for `pointerup` and `pointercancel` on `window`. |

`options.moveItem` is the REST `POST /api/rooms/{id}/playlist/items/{itemId}/move`
call from `usePlaylist`. The file's header comment mentions a
`playlist:reorder` socket message; the code does not send one — it calls
`moveItem`.

## `useActionLog.ts`

```ts
useActionLog() → { entries: ComputedRef<ActionLogEntry[]>, dispose: () => void }
```

Reads `room.actionLogEntries`, which the room store fills from every
`room:snapshot`; a panel mounted after the join therefore shows the current log
immediately. No filters. `dispose` is a no-op. Re-exports `ActionLogEntry`,
`formatLogTime`, `parseActionLog` and `parseActionLogEntry` from
`actionLogParse.ts`, and exports `ActionLogController =
ReturnType<typeof useActionLog>` for the panel's props typing.

## `actionLogParse.ts`

Pure parsing (no Vue, no stores), so the room store can parse every snapshot
without an import cycle.

| Symbol | Purpose |
| --- | --- |
| `ActionLogEntry` | Discriminated union: `KnownActionLogEntry` (`known: true`, `action: KnownAction`, `payload: ActionPayloadMap[action]`) or `UnknownActionLogEntry` (`known: false`, raw `payload`). Both carry `{id, at, roomId, actorUserId, actorUsername, error}`; `at` is the RFC 3339 string the server sends. |
| `ActionPayloadMap` | Action code → typed payload. The detail types come from the generated API types (`src/api/generated/types.gen.ts`), so the web and the Rust enum describe one wire shape. |
| `parseActionLogEntry(raw, roomIdFallback, index)` | Requires a non-empty string `action` and a string `at` that parses as an instant, else `null`. Synthesises `id = "<roomId>:<at>:<index>"` (the server sends no id). A known action with an object `payload` becomes `known: true`; everything else stays `known: false` with the raw payload (`{}` when absent). `error` is read from `playlist.resolve`/`playlist.item_error` when present. |
| `parseActionLog(frame)` | `[]` unless `frame.actionLog` is an array; parses each row in received order (newest first); `roomId` fallback is `frame.roomId` or `''`. |
| `formatLogTime(at)` | `HH:MM:SS` in the local timezone, zero-padded (`utils/instant`). |

Internals: `asRecord`, `asString`, `isKnownAction`, `payloadOf` (the parse
boundary that pairs `action` with `ActionPayloadMap[action]`), `errorOf`.

## `actionLogLabel.ts`

English presentation of internal action codes.

| Symbol | Purpose |
| --- | --- |
| `formatPosition(ms)` | `m:ss`, or `h:mm:ss` past an hour; `'--:--'` for `null`/negative. |
| `humanizeCode(code)` | Replace `:._-` runs with spaces, trim, capitalise the first letter. |
| `describeAction(entry)` | One English line for a `known: true` entry, switching on its action; `known: false` entries fall back to `humanizeCode`. |

Mapped codes and texts:

| Code | Text |
| --- | --- |
| `playback:pause` | `Paused at <pos>` |
| `playback:unpause` | `Playing from <pos>` |
| `playback:seek` | `Seeked to <pos>` |
| `playback:rate` | `Speed set to <n>×`, or `Speed changed` when not numeric |
| `playlist.add` | `Media added` |
| `playlist.remove` | `Item removed` |
| `playlist.reorder` | `Playlist reordered` |
| `playlist.retry` | `Item retried` |
| `playlist.resolve` | `Media could not be loaded[: <error>]` when `status === 'error'`, else `Media loaded` |
| `playlist.item_duration` | `Duration recorded` |
| `playlist.advance` | `Finished; next item started` (`reason === 'ended'`), else `Skipped; next item started` |
| `ownership.transferred` | `Room ownership transferred` |

Codes this version does not model (`playlist.select`, `playlist.refresh`,
`room.delete`, `playback:loop`, a future action) are `known: false` and fall
back to `humanizeCode`.
