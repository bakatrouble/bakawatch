# Local media and viewer preference composables

Source files in `web/src/composables/`:

- `localMediaFiles.ts` — no-socket helpers: in-memory provider registry, MIME
  gate, metadata probe, ABR math, FSA picker + `<input>` fallback, IndexedDB
  handle persistence, permission helpers.
- `useLocalShare.ts` — single-file provider: holds the `File`, queues it over
  REST, answers `local-media:read`, reload restore.
- `useLocalAbr.ts` — multi-file ABR publish.
- `useLocalSourceRetry.ts` — 403 recovery for local range URLs.
- `useViewerMediaPreferences.ts` — per-viewer stream/caption/audio choices.
- `usePlayerVolume.ts` — device volume/mute persistence.
- `useCopiedFlag.ts` — self-resetting "copied" flag.

## Local-file sharing flow

```mermaid
sequenceDiagram
    participant UI as LocalShareButton
    participant LS as useLocalShare
    participant Files as localMediaFiles
    participant REST as api/http/playlist
    participant Sock as RoomSocket
    participant Viewer as viewer browser

    UI->>LS: pickAndShare()
    LS->>Files: pickLocalMediaFile()
    Files-->>LS: file and handle
    LS->>Files: probeLocalDurationSeconds(file)
    LS->>Files: registerSharedFile(id, file)
    LS->>Files: persistHandleBestEffort(handle, record)
    LS->>REST: POST /api/rooms/:id/playlist/items/local
    LS->>Sock: local-media:ready (localMediaId, ready, name, sizeBytes, contentType)
    Viewer->>Sock: local-media:read (requestId, localMediaId, start, end)
    Sock-->>LS: on("local-media:read")
    LS->>Sock: sendBinary(chunk frame)
    Note over LS,Sock: JSON base64 chunk only when sendBinary fails
```

## `localMediaFiles.ts`

### In-memory provider registry

| Symbol | Purpose |
| --- | --- |
| `sharedFiles` (internal) | `Map<string, File>` — tab-local files, never uploaded. Module-level, so it survives component remounts but not a reload. |
| `getSharedLocalFile(localMediaId)` | The registered `File` or `null`. |
| `registerSharedFile(localMediaId, file)` | Adds/replaces an entry. |
| `forgetSharedFile(localMediaId)` | Removes an entry. |

### Picker support

| Symbol | Purpose |
| --- | --- |
| `FsFileHandle` (interface) | `{getFile(); queryPermission?(); requestPermission?()}` — the subset of the File System Access handle used here. |
| `canUseFilePicker()` | `typeof window.showOpenFilePicker === 'function'`. |
| `PickedLocalFile` | `{file: File; handle: FsFileHandle \| null}`. |
| `FileInputOpen` | `(accept: string, multiple: boolean) => Promise<File[]>` — the page-mounted `LocalFilePicker` registers its opener here. |
| `registerFileInput(open)` | Stores the opener; the returned disposer clears it only if it is still the same opener. |
| `pickLocalMediaFiles(maxCount)` | FSA picker when available: `showOpenFilePicker({types: PICKER_ACCEPT, multiple: true})`, slices to `max(1, maxCount)`, reads each `getFile()`; `null` on cancel or throw. Fallback: `pickViaInput('video/*,audio/*', true)` with `handle: null`. `null` when nothing was picked. |
| `pickLocalMediaFile()` | Single-file wrapper (`pickLocalMediaFiles(1)` first entry or `null`). |

Internals: `PickerWindow` / `pickerOf(window_)` cast; `pickViaInput` returns
`[]` when no opener is registered; `PICKER_ACCEPT` allows `video/*` and
`audio/*`.

### MIME gate and probe

| Symbol | Purpose |
| --- | --- |
| `resolveShareableMimeType(file)` | Declared `video/*` or `audio/*` type wins (trimmed, original case). Otherwise the lower-cased extension is looked up in `EXTENSION_MIME`; unknown → `null` ("not a playable local file"). |
| `ProbedMedia` | `{durationSeconds: number \| null; height: number \| null}`. |
| `probeLocalMedia(file)` | Creates an object URL and a hidden `<video preload="metadata" muted>`, resolves on `loadedmetadata` (finite positive `duration`/`videoHeight`, else `null`), on `error`, or after a 15 000 ms timeout. Revokes the URL and clears the timer in every path; settles once. |
| `probeLocalDurationSeconds(file)` | `(await probeLocalMedia(file)).durationSeconds`. |

`EXTENSION_MIME`: `mp4`/`m4v` → `video/mp4`, `mov` → `video/quicktime`, `webm`
→ `video/webm`, `mkv` → `video/x-matroska`, `ogv` → `video/ogg`, `mp3` →
`audio/mpeg`, `m4a` → `audio/mp4`, `oga`/`ogg` → `audio/ogg`, `opus` →
`audio/opus`, `wav` → `audio/wav`, `flac` → `audio/flac`, `aac` → `audio/aac`.

### ABR math

| Symbol | Purpose |
| --- | --- |
| `estimateBandwidth(sizeBytes, durationSeconds)` | `floor(sizeBytes * 8 / durationSeconds)`, clamped to `[1, 200_000_000]`; `1` for non-finite/non-positive input. Matches the server's 6 s segment slicing by size/duration. |
| `labelForHeight(height)` | `` `${Math.round(height)}p` ``. |

### IndexedDB handle persistence

| Symbol | Purpose |
| --- | --- |
| `PersistedHandleRecord` | `{localMediaId, roomId, filename, mimeType, sizeBytes, handle: FsFileHandle \| null}`. |
| `persistHandleBestEffort(handle, record)` | Opens `bakawatch-local-media` (store `handles`, key path `localMediaId`, created on upgrade), `put`s `{...record, handle}`, closes the DB. Every failure is swallowed: persistence is a bonus. |
| `listPersistedHandles(roomId)` | `getAll()`, filters to this `roomId`, coerces missing fields (`filename` `'Local media'`, `mimeType` `''`, `sizeBytes` `0`), keeps `handle` only when it is an object (else `null` so the caller can show a missing-handle notice). Rejects when the DB cannot be opened or read. |
| `queryHandlePermission(handle)` | `queryPermission({mode: 'read'})`; `null` when the handle has no permission API or the call throws (treated as already usable). |
| `requestHandlePermission(handle)` | `requestPermission({mode: 'read'})`; must run in a user gesture; same `null` rules. |

Database constants (internal): `IDB_NAME = 'bakawatch-local-media'`,
`IDB_STORE = 'handles'`. `openHandlesDb()` wraps `indexedDB.open(name, 1)` with
the store creation in `onupgradeneeded`.

## `useLocalShare.ts`

```ts
useLocalShare(socket, getRoomId) → controller
```

Re-exports `PickedLocalFile`, `canUseFilePicker`, `getSharedLocalFile`,
`pickLocalMediaFile`, `probeLocalDurationSeconds`, `resolveShareableMimeType`.

Types: `LocalShareResult = {ok, localMediaId, error}`;
`RestoreCandidate = {localMediaId, filename}`. The module also exports
`LocalShareController = ReturnType<typeof useLocalShare>`.

### Returned members

| Member | Type | Behaviour |
| --- | --- | --- |
| `sharing` | `Ref<boolean>` | A pick/share is in progress. |
| `shareError` | `Ref<string>` | Last failure text. |
| `lastSharedId` | `Ref<string \| null>` | Id of the last successful share. |
| `pickAndShare()` | `Promise<LocalShareResult>` | Rejects re-entry (`ok: false, error: null`). Opens the picker; a cancel returns `ok: false`. Runs `shareFile`; records `shareError` when it failed. `sharing` is reset in `finally`. |
| `shareFile(picked)` | `Promise<LocalShareResult>` | Validate (empty file → `'File is empty.'`; MIME gate → `'Only video or audio files can be shared.'`), mint `crypto.randomUUID()`, `registerSharedFile`, persist the handle when there is one, probe the duration, `POST /api/rooms/{id}/playlist/items/local`, then WS `local-media:ready {localMediaId, ready: true, name, sizeBytes, contentType}` (its boolean result is ignored). A failed queue call forgets the file and returns the `ApiError` message or `'Could not queue the file.'`. |
| `restoreCandidates` | `Ref<RestoreCandidate[]>` | Persisted handles for this room that are not registered in memory. |
| `restoreNotice` | `Ref<string>` | Text for the restore banner (see `refreshRestore`/`regrantAccess`). |
| `regranting` | `Ref<boolean>` | A re-grant pass is running. |
| `refreshRestore()` | `Promise<void>` | Reads persisted records (silently returns when the read throws). Candidates = records with a handle and no in-memory file. Notice: `N local file(s) need access re-granted after reload before this browser can serve them again.`; else `N saved file handle(s) are missing; those files must be shared again.`; else empty. |
| `regrantAccess()` | `Promise<void>` | User-gesture step. Rejects re-entry. Re-reads records (failure → "Could not read the saved file handles."). For each candidate: `queryHandlePermission`, then `requestHandlePermission` when not granted; a `null` result counts as usable; a denied/rejected state keeps the candidate listed. Granted handles are re-read with `handle.getFile()` and re-registered. Updates `restoreCandidates` (remaining), `restoreNotice` (`remaining`, else `failed`, else empty). `regranting` reset in `finally`. |
| `abrSharing`, `abrError`, `pickAndShareAbr` | from `useLocalAbr` | See below. |
| `dispose()` | `void` | Unsubscribes `local-media:read` and disposes the ABR controller (also on unmount). |

### Lifecycle and internals

| Member | Purpose |
| --- | --- |
| `socket.on('local-media:read', …)` | Fire-and-forget `answerRead(message)`. |
| `onMounted` | `void refreshRestore()` — a reload shows the banner without a gesture. |
| `onUnmounted` | `dispose()`. |
| `send(type, fields)` (internal) | `socket.send({type, roomId, ...fields})`. |
| `encodeChunkFrame(requestId, bytes)` (internal) | Binary G03 frame: `u32` big-endian id length, the UTF-8 id, then the raw bytes. Errors have no binary form. |
| `bytesToBase64(bytes)` (internal) | Chunked (`0x8000`) `String.fromCharCode` + `btoa`. |
| `answerRead(message)` (internal) | `unwrapPayload`; requires string `requestId` and `localMediaId`. Missing file → JSON `local-media:chunk {requestId, error: 'provider_unavailable'}`. Range validation (`start`/`end` finite numbers, `start >= 0`, `end >= start`, `start < file.size`) else `'invalid_range'`. Reads `file.slice(start, min(floor(end), size-1) + 1)`; a read throw → `'read_failed'`. Sends binary first (`socket.sendBinary`), and only when that returns `false` sends the JSON base64 form `{requestId, localMediaId, data}`. |

## `useLocalAbr.ts`

Multi-file ABR publish: the owner picks up to 8 files of different heights in one
dialog; the first file is the parent. Each file is shared like a single file,
then `local-media:abr:publish` ties the renditions to the parent. No transcoding:
the user picks the variant files.

Export `ABR_MAX_FILES = 8`, `AbrShareResult = {ok, parentLocalMediaId, error}`,
and `LocalAbrController = ReturnType<typeof useLocalAbr>`.

| Member | Behaviour |
| --- | --- |
| `abrSharing` / `abrError` | Progress flag and last error. |
| `pickAndShareAbr()` | Rejects re-entry. Picks up to 8 files (`null` on cancel). Validates each file: empty → `"\"<name>\" is empty."`; bad MIME → `"\"<name>\" is not video or audio."`. Probes all files; parent duration (first file) must be known (`'Could not read the parent file duration.'`). Every file must report a positive height (`"… has no detectable video height."`) and all heights must be distinct (`'ABR files must have different heights (one file per rendition).'`). Shares each variant in order; a failure forgets the already-shared ids and returns `'Could not add the file to the playlist.'`. Then sends `local-media:abr:publish {parentLocalMediaId, durationSec, variants}`, each variant `{localMediaId, height, bandwidth: estimateBandwidth(size, parentDuration), label: labelForHeight(height), mimeType, sizeBytes, name}`. `abrSharing` reset in `finally`. |
| `dispose()` | Empty (no subscriptions); present for symmetry and called by `useLocalShare.dispose`. |

Internals: `send(type, fields)`; `shareVariantFile(file, handle, mimeType,
durationSeconds)` — mint id, register the file, persist the handle best-effort,
`POST /api/rooms/{id}/playlist/items/local`, WS `local-media:ready`, return the
id or `null` on a queue failure (forgetting the file).

## `useLocalSourceRetry.ts`

A range request answering 403 means the viewer capability expired or rotated.
One `viewer:remint` per source path, then the rotated `session:capabilities`
rebuilds the URL for the retry. The app never loops.

| Symbol | Purpose |
| --- | --- |
| `SourceRetryAction` | `'remint-and-retry' \| 'give-up'`. |
| `decideSourceRetry(status, retriesUsed)` | `'remint-and-retry'` only for `status === 403 && retriesUsed < 1`; else `'give-up'`. |
| `useLocalSourceRetry(socket, getRoomId, getSrc, fetchImpl = fetch)` | Returns `{probe}`. Watches `getSrc` (not immediate) and probes every non-empty value. |

Internals: `reminted: Set<string>` (per path); `sourceKey(src)` strips the query
so a rotated `?vt=` is still the same entry; `probe(src)` ignores non
`/api/media/local/` sources, issues `fetch(src, {headers: {Range: 'bytes=0-0'}})`
and drains the body (a throw returns silently), then, when the decision is
remint, records the key (bounded: drops the oldest past 50) and sends WS
`viewer:remint {roomId}`.

## `useViewerMediaPreferences.ts`

Per-viewer stream, audio and caption choices: parses the snapshot item extras
for the whole playlist plus the viewer's own stored preferences, sends
`viewer:media:preferences` on change, and applies caption tracks directly to the
media element so captions never remount the player.

Options (`ViewerMediaPreferencesOptions`): `socket`, `getRoomId`, `getItemId`,
`getSelfUid`, `getPlayer`, `canSend` (preference writes are room mutations). The
module also exports `ViewerMediaPreferences =
ReturnType<typeof useViewerMediaPreferences>`.

### Caption states

- No choice yet → the item's default track (device state may pick one).
- Explicit off → kept client-side and in `devicePrefs` (`subtitlesEnabled =
  'off'`), because the wire cannot store "off" (`textTrackId: null` clears the
  key).
- A chosen track → `textTrackId` on the wire and `devicePrefs` language updated.

### Returned members

| Member | Type | Behaviour |
| --- | --- | --- |
| `streams`, `captions`, `audios` | refs | Choices of the current item (`StreamChoice[]`, `CaptionChoice[]`, `AudioChoice[]`). |
| `streamId` | `Ref<string \| null>` | Selected stream, `null` = default. |
| `captionSelection` | `Ref<CaptionSelection>` | Three-state caption choice. |
| `audioId` | `Ref<string \| null>` | Selected audio rendition. |
| `preferredSrc` | computed | `null` when no stream is chosen; else the chosen stream's `src` when non-empty. Plays through the existing source binding. |
| `preferredAudioSrc` | computed | `null` when no audio is chosen; else the chosen audio's `src` when non-null. Takes precedence over `preferredSrc` (each such source carries its own audio). |
| `chooseStream(id)` | function | No-op without an item id or when the id is not in `streams`. Sets `streamId`, sends `{streamId: id}`. |
| `chooseAudio(id)` | function | No-op without an item id or for an unknown/`src: null` choice. Sets `audioId`, sends `{audioTrackId: id}`, `publishAudio()`. |
| `chooseCaption(pick)` | function | `track` pick: finds the track by label, sets `{kind: 'track', id}`, stores `on` + the track's language. `off`: `CAPTIONS_OFF_SELECTION`, stores `off`. `on`: `captionSelectionForDevice('on', language, captions)`, stores `on`. Sends `textTrackId` only for the `track` (id) and `off` (`null`) picks — an `on` pick leaves the wire unchanged; then `applyCaptionToPlayer()`. |
| `onPlayerReady` | function | `applyCaptionToPlayer` (bound for the page's player-ready hook). |

### Internals

| Name | Purpose |
| --- | --- |
| `choicesByItem` | `Map<itemId, {streams, captions, audios, unavailableCaptions}>` from the last snapshot (controls can move the current item without a following snapshot). |
| `stored` | `Map<itemId, StoredMediaPreference>` from `parseOwnPreferences(frame, selfUid)`. |
| `send(itemId, fields)` | Gated on `canSend()`. Logs `logPreferenceSend(itemId, key)` per field key (keys only, never values; the item id is hashed), then WS `viewer:media:preferences {roomId, itemId, ...fields}`. |
| `applyCaptionToPlayer()` | Needs a media element and at least one caption choice; computes the wanted label and flips `mode` (`'showing'`/`'disabled'`) on the element's `TextTrackList` entries whose labels are managed. Never touches the DOM otherwise. |
| `publishAudio()` | `publishSwitchableAudio(audios, selected)` where `selected` is `audioId` or the default audio's id. |
| `resolveCurrent()` | Loads `streams`/`captions`/`audios` from `choicesByItem` for the item, publishes unavailable captions and the auto-dubbed label set, then resolves `streamId`, `captionSelection` (stored track when it still exists, else the device default) and `audioId` (when the stored choice still exists), then `publishAudio()` and `applyCaptionToPlayer()`. |
| `onSnapshot(message)` | `unwrapPayload`; refreshes `stored`; rebuilds `choicesByItem` from `frame.playlist` through `parseItemMediaChoices`; `resolveCurrent()`. |
| `watch(getItemId)` | `resolveCurrent()` on item change. |
| `registerAudioChooser(chooseAudio)` / `registerCaptionPicker(chooseCaption)` | Publish the handlers to the player skin (`player/audio-choices.ts`, `player/caption-choices.ts`); both cleared on unmount, as are the watcher and the snapshot subscription. |

Device-preference writes are the only persistence here:
`setSubtitlesEnabled`, `setSubtitleLanguage` (localStorage via the
`device-prefs` store).

## `usePlayerVolume.ts`

Applies and saves device volume/mute for the native media element and the
YouTube adapter alike (both carry `volume`/`muted` and fire `volumechange` on
themselves).

| Symbol | Purpose |
| --- | --- |
| `VolumeTarget` | `EventTarget & {volume: number; muted: boolean}`. |
| `usePlayerVolume(getTarget)` | Returns `{apply}`. |

| Member | Behaviour |
| --- | --- |
| `apply()` | No-op without a target. Swaps the `volumechange` listener when the target changed (the element's own events: a shadow-root element does not reach window listeners). Then writes `target.volume = prefs.playerVolume`, `target.muted = prefs.playerMuted`. |
| `onVolumeChange()` (internal) | Ignores automatic mutes (`consumeAutomaticMute(target)` from `player/automatic-mute.ts`), otherwise saves volume and mute through the store. Only the applied target is listened to, so a fresh player's defaults are never saved before the saved state is applied. |
| `onUnmounted` | Removes the listener. |

## `useCopiedFlag.ts`

```ts
useCopiedFlag(ms = 2000) → { copied: Ref<boolean>, set(next: boolean): void }
```

`set(true)` clears any timer and arms one `setTimeout(ms)` that resets `copied`
to `false`; `set(false)` only clears. `onBeforeUnmount` clears the timer. Used by
copy-link buttons.
