# User actions: playlist and media

Scope: adding a URL, previewing and importing a playlist link, sharing a local
file (single and ABR set), reordering by drag, removing, retrying, re-adding
and advancing, skipping, and the resolver follow-ups that fill item metadata.

Where the UI lives: `web/src/components/playlist/PlaylistPanel.vue` and
`PlaylistRowActions.vue` inside the room sidebar's Playlist tab. The add form
and the row actions render only when `canMutate` is true (owner/moderator).
The playlist is a **queue**: the head is the playing item; clicking a row
never switches playback (`playlist:select` is refused server-side with
`selection_locked` and no UI sends it).

State source of truth: the server fans out `room:snapshot` after every
mutation; the frontend ignores HTTP answer bodies and re-renders from the
snapshot (`web/src/composables/usePlaylist.ts`, `web/src/stores/room.ts:onSnapshot`).
Because of that, the actor's own optimistic state is limited to the drag
reorder preview.

---

## 1. Add a single media URL

**Where it starts.** `PlaylistPanel.vue`: the `Media URL` input
(`aria-label="media url"`) + `Add Media` submit button inside
`<form @submit.prevent="onAdd">`. Submit is disabled while the input is blank.

**Preconditions.** `canMutate` (owner/moderator). The server also requires a
resolvable caller: session account, or for anonymous callers the browser pair
verified against the room's stored identity hash.

**Frontend chain.**

1. `onAdd` → `isPlaylistLink(url)` (`web/src/composables/playlistImport.ts`
   checks for a `list=` query parameter on an http(s) URL). A playlist link
   goes to action 2; otherwise:
2. `PlaylistController.addUrl` (`web/src/composables/usePlaylist.ts`) →
   `web/src/api/http/playlist.ts:addPlaylistUrl` →
   `POST /api/rooms/{id}/playlist/items` body `{url, identity?}` (the
   anonymous pair is attached by `identityFields()` when localStorage holds
   one).
3. On success the input clears. The HTTP answer (the created item) is not
   applied; the snapshot does it.
4. On failure: a `playlist-preview-required` answer routes to
   `requestPreview(url)` (action 2, for a Jellyfin series/season link); every
   other failure sets `addError`, rendered under the input (`role="alert"`).

**Wire.** `POST /api/rooms/{id}/playlist/items` → `201 PlaylistItem`.

**Backend chain.**

1. `crates/api/src/routes/playlist/add.rs:add_url_handler` decodes
   `AddUrlRequest`, normalizes Jellyfin links with
   `bakawatch_media::resolve::jellyfin::normalize_pasted` (invalid shape →
   `400 invalid_payload`), and refuses a series/season link with
   `409 playlist_preview_required`.
2. `crates/realtime/src/playlist/rest/mutation.rs:mutate`:
   `load_and_authorize` (`crates/realtime/src/playlist/rest/auth.rs`) loads the room (`404`), resolves the
   caller, verifies the anonymous hash, computes the role (owner by id, else
   the participant row, else the room's default join role) and applies
   `can_mutate` (`403 unauthorized`).
3. The op closure calls
   `crates/realtime/src/playlist/cmd.rs:add_resolving`:
   - rejects an empty URL (`BadPayload`);
   - rejects when `playlist.len() >= room_playlist_limit` (`playlist_limit`);
   - runs the SSRF gate
     (`bakawatch_egress::guard::assert_public_http_url_resolved_with_allowlist`
     over `SystemDns` and the configured allow list) → `ssrf_blocked` with the
     reason as `detail`;
   - appends `PlaylistItem {id: "item-{structural_revision}", source_kind:
     "remote_url", ingest_status: "resolving", source_url}` and logs
     `playlist.add {itemId, url}`.
4. `save_and_fanout` persists with `store.live.put_state` and publishes
   `room:snapshot`.
5. `finish_resolve` runs the resolver synchronously for the add
   (`resolve::live::run_resolver`), mints proxy URLs (`resolve::mint`) and
   applies `apply_resolved` / `apply_resolve_error`, then saves and fans out a
   second snapshot. The handler answers `201` with the final item.

**Store writes.** `room:{id}:state` (playlist, action log, structural
revision) twice for a successful add (before and after the resolve).

**Resulting UI.**

- Actor: the snapshot adds the row (`Resolving…` with a spinner) and then
  replaces it with the resolved title, duration/thumbnail visibility and
  `ready`; for a failure the row shows the ingest error in red and gains
  `Retry` / `Remove`.
- Other members: the same two snapshots; no toast. The Logs tab shows
  `Media added` then `Media loaded` or `Media could not be loaded: …`.

**Errors.** `403` → `You are not allowed to change the playlist.`;
`404` → `Room not found.` / `The playlist item was not found.`;
`409 playlist_limit` → `The playlist is full.`;
`400 ssrf_blocked` → a host-specific sentence (`This address (host) is on a
private network…`, `This host (host) is not allowed…`);
`409 playlist_preview_required` → preview; other statuses → the problem
detail or `Queue failed (HTTP n).`

```mermaid
sequenceDiagram
    autonumber
    actor U as Owner
    participant PP as PlaylistPanel
    participant C as usePlaylist
    participant H as api/http/playlist
    participant A as add_url_handler
    participant M as rest mutate
    participant R as resolve/finalize
    participant F as fanout
    U->>PP: paste URL + Add Media
    PP->>C: addUrl(url)
    C->>H: addPlaylistUrl(roomId, url)
    H->>A: POST /rooms/{id}/playlist/items
    A->>M: authorize + add_resolving + save
    M->>F: room:snapshot (resolving item)
    A->>R: run_resolver + apply
    R->>F: room:snapshot (ready or error)
    A-->>H: 201 item
    H-->>C: item (ignored)
    F-->>PP: snapshots render the row
```

---

## 2. Preview a playlist link (series / YouTube playlist)

**Where it starts.** Same form. `onAdd` sees `list=` (or the single-add
answer was `playlist_preview_required`) → `requestPreview(url)`.
`PlaylistImportDialog.vue` opens automatically because
`previewPending`/`preview`/`previewError` drive `open`.

**Frontend chain.** `requestPreview` sets `previewPending` and sends
`{type:'playlist:preview', roomId, url}` on the room socket. The dialog cannot
be dismissed while pending (`:dismissible="!previewPending"`). The controller
listens for `playlist:preview:result` (`onPreviewResult`) and for
`room:error` while a preview is pending (`onRoomError` sets `previewError`).
Cancel / Escape / overlay close → `dismiss` → `clearPreview()`; a late
result is dropped because the state is cleared (and the dialog stays closed).

**Wire.** `playlist:preview {url}` → `playlist:preview:result {previewId,
entries[], truncated, totalCount}` on the sender's socket only, or
`room:error` on failure.

**Backend chain.** `crates/ws/src/inbound/playlist.rs:handle_playlist_preview`
→ `hub::preview::run_preview`:

- gate: `Mutate` (owner/moderator); bucket `PlaylistPreview` 30-message
  burst, one cell per 2 s (30/min) per `(room, user)`;
- SSRF-gated enumeration of a flat playlist, capped at
  `PLAYLIST_IMPORT_MAX_ITEMS`;
- the record is stored at `playlist:preview:{previewId}` with TTL 900 s,
  bound to the room and the caller;
- entries carry `entryId`, `index`, `title`, `durationSeconds`, `isLive`
  (always false for flat previews), `duplicate` (already in the room playlist
  or repeated inside the preview), `unavailable`, `thumbnailUrl`.

**Store writes.** `playlist:preview:{id}` (TTL 900 s). No room state changes.

**Resulting UI.** Dialog lists entries with thumbnails; available and
non-duplicate entries are checked by default (`selectableEntryIds`); duplicate
and unavailable rows are disabled with a reason (`already in playlist`, or
the server's unavailability text). `Select all`, per-entry checkboxes, a
selected count, and `Import (n)` in the footer. A truncated list shows
`Showing the first N entries…`.

**Errors.** `ssrf_blocked`, `rate_limited`, `invalid_payload`,
`room_not_found` show in the dialog (while pending) via `previewError`.

---

## 3. Import the selected entries

**Where it starts.** `PlaylistImportDialog.vue` footer → `Import (n)` →
`onImport` → `controller.confirmImport(previewId, selected)`.

**Frontend chain.** `confirmImport` (`web/src/composables/usePlaylist.ts`) →
`web/src/api/http/playlist.ts:importPlaylist` →
`POST /api/rooms/{id}/playlist/import` body `{previewId, entryIds, identity?}`.
The per-entry `outcome` is stored as `importResult` and rendered:
`Added n, skipped n, failed n.` `importPending` disables the button. The
dialog stays open until dismissed, so the result stays visible.

**Wire.** `POST /api/rooms/{id}/playlist/import` → `200 ImportResponse
{outcome:{added[], skipped[], failed[]}}`.

**Backend chain.**

1. `crates/api/src/routes/playlist/import.rs:import_handler` parses the body
   through the same parser the socket used (`parse_import_payload_value`).
2. `rest/mutation.rs:import_preview`: authorize; `load_import_preview` reads
   the record and checks it belongs to this room and caller (`404
   preview_not_found`, `403` otherwise); `playlist::import::import_entries`
   appends each entry as a lazy item, skipping duplicates and overflowing the
   room limit into `skipped`, and unavailable entries into `failed`; saves and
   fans out `room:snapshot`.
3. `head_follow_up` resolves the new head synchronously (it plays next); every
   remaining lazy remote item in the playlist is enqueued on the process-wide
   paced resolve queue (`hub::resolve_queue`), each resolving in the
   background and fanning out its own snapshot
   (`hub::playlist::run_resolve_job`).
4. A `room:error` produced by a background resolve is targeted at the actor
   (`FanoutEvent::room_target`); successful snapshots go to the room.

**Store writes.** `room:{id}:state` plus one entry per imported item's
resolve; preview record stays until TTL/delete.

**Resulting UI.** Rows appear immediately as `Resolving…`, then fill in as
resolves finish (head first). The Logs tab shows one `Media added` per entry
and later `Media loaded` entries.

**Errors.** `400 invalid_payload`, `403 unauthorized`, `404 room_not_found` /
`preview_not_found`, `500 internal_error`; shown inline in the dialog
(`importError`).

```mermaid
sequenceDiagram
    autonumber
    actor U as Owner
    participant D as PlaylistImportDialog
    participant C as usePlaylist
    participant RS as RoomSocket
    participant H as api/http/playlist
    participant API as import_handler
    participant I as import_entries
    participant Q as resolve queue
    participant F as fanout
    U->>D: Add Media with list= URL
    D->>C: requestPreview(url)
    C->>RS: playlist:preview
    RS-->>C: playlist:preview:result
    U->>D: tick entries + Import
    D->>C: confirmImport(previewId, ids)
    C->>H: importPlaylist(...)
    H->>API: POST /playlist/import
    API->>I: authorize + import entries + save
    I->>F: room:snapshot
    API->>Q: enqueue lazy entries
    Q->>F: snapshot per resolved item
    API-->>H: outcome
    H-->>C: result counts
```

---

## 4. Share a local file from the provider browser

**Where it starts.** `PlaylistPanel.vue` → `Share Local File` button →
`onShare` → `share.pickAndShare()`. The file picker is
`web/src/composables/localMediaFiles.ts` (File System Access API when
available, else the hidden `<input type=file>` in
`web/src/components/playlist/LocalFilePicker.vue`).

**Preconditions.** `canMutate`; `props.share` exists; the file is non-empty
and its MIME is video/audio (`resolveShareableMimeType`).

**Frontend chain.**

1. `pickLocalMediaFile` returns `{file, handle}` (handle only with FSA).
2. `useLocalShare.shareFile`:
   - rejects empty / non-media files with an inline `shareError`;
   - `localMediaId = crypto.randomUUID()`;
   - `registerSharedFile(id, file)` keeps the File **in memory** (no upload);
   - with an FSA handle, `persistHandleBestEffort` stores it in IndexedDB for
     reload re-grant;
   - `probeLocalDurationSeconds(file)` (hidden video element) for
     `durationSeconds`;
   - `POST /api/rooms/{id}/playlist/items/local`
     (`addPlaylistLocal`) with `{localMediaId, name, mimeType, sizeBytes,
     durationSeconds?}`;
   - sends `local-media:ready {localMediaId, ready:true, name, sizeBytes,
     contentType}` on the room socket;
   - failure before ready → `forgetSharedFile` and inline error.
3. The button label becomes `Sharing…` while busy.

**Wire.** `POST /api/rooms/{id}/playlist/items/local` (REST) then
`local-media:ready` (WS).

**Backend chain.**

1. `add_local_handler` → `rest::mutation::mutate` → `playlist::local::
   parse_add_local` (UUID id, sanitized title ≤256 chars, MIME ≤128, size
   1 B–1 TiB, duration ≤24 h) → `add_local` appends
   `source_kind:"local_file"`, `playback_mode:"relay"`,
   `ingest_status:"resolving"`, extras `localMediaId`,
   `localOriginUserId`, `localMimeType`, `localSizeBytes`,
   `durationSeconds?`; saves and fans out a snapshot.
2. `crates/ws/src/inbound/local_media.rs:handle_local_ready` (gate `Mutate`,
   then `room_and_owner`) → `hub::local_media::mark_ready`:
   `store.media.meta_put` + `owner_add`, `providers.mark_ready(room, id,
   owner, socket)`, then `playlist::local::apply_local_ready` flips the first
   matching `resolving` item to `ready`, stamps `playable_url =
   "/api/media/local/{id}"`, logs `playlist.resolve {status:"ready"}`,
   persists and fans out a snapshot.

**Store writes.** `room:{id}:state`; `media:local:{id}` meta; the per-room
media index sets (owner/ids) used for deletion sweeps.

**Playback by viewers (read path).**

1. The snapshot's `playableUrl` plus the viewer's `viewerToken` from
   `session:capabilities` become `src` through
   `stores/room-local-source.ts:buildLocalSource` →
   `/api/media/local/{id}?vt=…&uid=…`.
2. `GET`/`HEAD` range request → `crates/api/src/routes/local_range.rs` →
   `bakawatch_media::local::serve::serve`: capability check, meta lookup,
   provider presence, block fetch.
3. The server asks the provider over the socket: targeted
   `local-media:read {requestId, localMediaId, start, end}`.
4. The provider's `useLocalShare.answerRead` slices the in-memory File and
   replies with a binary `local-media:chunk` frame (u32 big-endian id length,
   request id, bytes) when possible, else JSON base64; range errors reply
   `{requestId, error}`.
5. `crates/ws/src/inbound/local_media.rs:handle_binary_chunk` /
   `handle_local_chunk` → `hub::local_media::accept_chunk_*` completes the
   parked read; the HTTP response returns `200`/`206` bytes.
6. A `403` on the range request makes `useLocalSourceRetry.probe` send
   `viewer:remint` once per source path; the answer `session:capabilities`
   carries a fresh `viewerToken` and the URL rebuilds for the retry.
   `410 owner_offline` is returned while no provider socket is registered for
   the media; only a fresh `local-media:ready` (sharing again, or an ABR
   re-publish) registers a new socket. The re-grant flow re-reads the File
   into the provider registry so reads can be answered, but it does not send
   `local-media:ready` itself.

**Resulting UI.** The provider sees the new row and its own file playing;
everyone else streams it through the provider's tab. If the provider closes
the tab, viewers get `owner_offline` and the player's error state.

**Reload restore.** On mount `useLocalShare.refreshRestore` lists persisted
handles for the room. Candidates that are not in memory show
`N local file(s) need access re-granted…` and the `Re-grant file access`
button → `regrantAccess` (permission query/request, then `registerSharedFile`
with a fresh `handle.getFile()`). Missing handles are reported and must be
shared again.

```mermaid
sequenceDiagram
    autonumber
    actor P as Provider
    actor V as Viewer
    participant PP as PlaylistPanel
    participant LS as useLocalShare
    participant API as playlist REST
    participant RT as realtime local_media
    participant F as fanout
    participant RG as local range route
    P->>PP: Share Local File + pick
    PP->>LS: pickAndShare
    LS->>API: POST /playlist/items/local
    API->>F: room:snapshot (resolving)
    LS->>RT: local-media:ready
    RT->>F: room:snapshot (ready, playableUrl)
    V->>RG: GET /api/media/local/{id}?vt=
    RG->>F: targeted local-media:read
    F-->>LS: local-media:read
    LS->>RT: local-media:chunk (binary or JSON)
    RT-->>RG: bytes
    RG-->>V: 206 audio/video
```

---

## 5. Share an ABR rendition set

**Where it starts.** `PlaylistPanel.vue` → the ellipsis button
(`aria-label="More share options"`) → `Share ABR set (up to 8 files)` →
`onShareAbr` → `useLocalAbr.pickAndShareAbr`.

**Frontend chain.**

1. `pickLocalMediaFiles(8)`; every file must be non-empty, video/audio, have a
   detectable height, and have a distinct height from the others; the parent
   duration must be readable.
2. Each file is shared like action 4 (`shareVariantFile`: memory registry,
   handle persist, `POST .../items/local`, `local-media:ready`), collected in
   order (the first file is the parent).
3. `local-media:abr:publish {parentLocalMediaId, durationSec, variants:
   [{localMediaId, height, bandwidth, label, mimeType, sizeBytes, name}]}` is
   sent on the socket. Bandwidth is estimated from size and duration; labels
   come from the height (e.g. `720p`).
4. Any failure before the publish forgets the already shared files and shows
   `abrError`.

**Backend chain.** `crates/ws/src/inbound/local_media.rs:handle_abr_publish`
(gate `Mutate`) → `crates/realtime/src/hub/abr.rs:publish`: parse/validate
1–8 renditions, check room match and provider/owner ownership (`unauthorized`
otherwise), store the ABR record on the parent meta
(`apply_abr_to_meta`), bump the room's structural revision (item points at
the HLS master), fan out a snapshot and answer the sender with
`local-media:ready` for the parent.

**Store writes.** `media:local:{parent}` (ABR record), `room:{id}:state`.

**Resulting UI.** The server restamps the parent item's `playableUrl` to
`/api/media/local/{id}/hls` (`restamp_abr_playable`) and bumps the structural
revision, so the room then loads that URL. The client selects the HLS engine
through `stores/room-local-source.ts:isHlsSource`, which accepts `.m3u8` and the
local ABR master path `/api/media/local/{id}/hls` (with or without a query).
The `room.ts`, `Player.vue` and `Embed.vue` pages all use it. The content-type
probe still runs only for `/api/media/proxy/` paths; the HLS flag alone picks
the engine for the ABR master. The quality list, when the manifest is parsed, comes from the HLS
manifest rather than the item's `mediaStreams` extras (the ABR publish does
not rewrite them).

---

## 6. Reorder by dragging a row

**Where it starts.** A playlist row in `PlaylistPanel.vue`; drag only when
`canMutate` and `index !== 0` (the head is pinned), on the primary button,
and not starting on a button/link/input
(`web/src/composables/playlistDrag.ts`).

**Preconditions.** Owner/moderator. The row's current item cannot be dragged.

**Frontend chain.**

1. `onPointerDown` records a pending drag; movement beyond 4 px starts it.
2. The dragged row follows the pointer on a vertical rail; other rows slide
   with a FLIP animation; the displayed order is local (`dragOrder`).
3. On release the final order is compared with the order at drag start; if it
   changed, `options.moveItem(id, to)` → `usePlaylist.moveItem` →
   `web/src/api/http/playlist.ts:movePlaylistItem` →
   `POST /api/rooms/{id}/playlist/items/{itemId}/move {toIndex, identity?}`.
4. The optimistic order is dropped when the server snapshot changes the item
   list.

**Backend chain.** `crates/api/src/routes/playlist/edit.rs:move_handler` →
`mutate` → finds the item's index by id (`404 item_not_found` if gone) →
`playlist::cmd::reorder(room, from, to)`:
bounds-check (`invalid_payload` outside the list), remove + insert, and if
the head changed, reset the timeline to 0 (and clear SponsorBlock state and
pointers) because a different item is now current; logs
`playlist.reorder {from, to}`; saves and fans out `room:snapshot`.

**Store writes.** `room:{id}:state` (playlist order, possibly timeline,
action log, revision).

**Resulting UI.** All clients re-render in the new order. Moving the head away
makes the new head start from 0 on every player (the timeline reset is
announced in the same snapshot; clients sync through `onSnapshot` /
`applyToPlayer`). The Logs tab shows `Playlist reordered`.

**Errors.** `403`, `404`, `400`, `500` → `reportFailure` toast
(`You are not allowed…`, `The playlist item was not found.`, etc.).

---

## 7. Remove an item

**Where it starts.** `PlaylistRowActions.vue`: the trash button
(`aria-label="remove"`, `title="Remove"`). Rendered for every row when
`canMutate`: for an errored row alongside `Retry`, and for non-current rows on
its own. The current row normally shows skip + the advance dropdown instead; a
current row **in error** gets retry + remove from the error block as well as
the skip controls.

**Frontend chain.** `controller.removeItem(id)` →
`DELETE /api/rooms/{id}/playlist/items/{itemId}` with the anonymous pair in
the body. No local removal; the snapshot re-renders.

**Backend chain.** `edit.rs:remove_handler` → `mutate` →
`playlist::cmd::remove`: find by id (`404`), remove; removing index 0 resets
the timeline (playback hands over to the next item or nothing); log
`playlist.remove {itemId}`; save + `room:snapshot`.

**Resulting UI.** The row disappears for everyone. Removing the head starts
the next item from 0 (if any) and the room keeps playing/paused as it was,
except that the timeline reset clears SponsorBlock state and pointers.

**Errors.** Same mapping as actions 1/6.

---

## 8. Retry a failed item

**Where it starts.** `PlaylistRowActions.vue`, only when
`item.ingestStatus === 'error'`: the rotate icon (`aria-label="retry"`).

**Frontend chain.** `controller.retryItem(id)` →
`POST /api/rooms/{id}/playlist/items/{itemId}/retry` (body: anonymous pair).

**Backend chain.** `edit.rs:retry_handler` → `mutate` → `retry_reset`
(`ingest_status = "resolving"`, removes `ingestError` and `error`) → follow-up
`{itemId, url: source_url, name}` → `finish_resolve`; a local file has an
empty source URL, so the resolver is skipped and the item waits for the
provider's `local-media:ready` again (which will not come unless the provider
re-shares or re-grants; the item stays `resolving`). Saves and fans out after
the reset and again after the resolve.

**Resulting UI.** The row switches to `Resolving…` then `ready` or the new
error, for everyone.

---

## 9. Skip to the next item

**Where it starts.** `PlaylistRowActions.vue`, current row (`index === 0`):
the skip button (`aria-label="skip"`, `title="Skip to next"`), disabled when
`index >= count - 1` (nothing to advance into).

**Frontend chain.** `controller.advanceItem(item.id, 'skip')` →
`{type:'playlist:advance', roomId, itemId, reason:'skip'}` on the room socket.

**Backend chain.** `Router::route` (no bucket, no gate) → `handle_playlist` →
`authorize_advance(role, "skip")` requires the mutation right (`unauthorized`
otherwise) → `crates/realtime/src/playlist/advance.rs:advance` (head match,
≥2 items, skip permission) → removes the head, unpauses, resets the timeline,
logs `playlist.advance {reason:"skip"}` → `room:snapshot` fan-out.

**Resulting UI.** The skipped row disappears; the next item starts at 0 for
everyone; the Logs tab shows `Skipped; next item started`.

**Errors.** Guest (bypassed UI) → `unauthorized`; stale `itemId` → silent
no-op.

---

## 10. Re-add the current item and advance

**Where it starts.** `PlaylistRowActions.vue`, current row: the ellipsis
(`aria-label="More advance options"`) → `Re-add and advance`. Disabled when
the item has no `sourceUrl` or there is no next item.

**Frontend chain.** `reAddAndAdvance` awaits `controller.addUrl(sourceUrl)`;
only on success does it call `controller.advanceItem(item.id, 'skip')`, so a
refused add leaves the current item playing.

**Backend chain.** A normal add (action 1, appended at the end) followed by a
normal skip (action 9).

**Resulting UI.** The same item starts over now and is queued again at the
end; two snapshots arrive (add + advance). The Logs tab shows
`Media added` and `Skipped; next item started`.

---

## 11. Resolver follow-ups (shared by several actions)

- **Add / retry:** the handler resolves synchronously before answering, so the
  created/updated item already carries its final state in the `201`/`200`
  body (still not used by the client) and in the last snapshot.
- **Import:** the head resolves synchronously; the rest go to the paced queue
  (`hub::playlist::run_resolve_job`), which publishes snapshots and
  actor-targeted `room:error` frames as they finish.
- **First play of a lazy item:** when the queue advances onto an item still
  `resolving` with a source URL, `resolve::first_play` runs; the result is
  persisted and fanned out the same way.
- **Duration and thumbnail probes:** after a resolve,
  `hub::playlist::spawn_background_jobs` runs the duration probe and then the
  thumbnail job; each successful job saves and fans out a snapshot, which is
  how rows gain duration and thumbnails.
- **Local files:** never resolved by yt-dlp; `local-media:ready` flips them.

**Item extras written by the resolver** (`apply_resolved`): `mediaStreams`,
`textTracks`, `audioTracks`, `unavailableTextTracks`, `defaultStreamId`,
`isLive`, chapters, sponsor segments, `thumbnailUrl`, `durationSeconds`,
`author`. The playlist row and the player's track menus read these.

---

## 12. Server-supported playlist actions with no UI trigger

These message types are implemented but nothing in `web/src` sends them
(grep: only generated types and the action-log labels):

- `playlist:select` — always refused with `room:error` /
  `selection_locked`; row clicks are not wired.
- `playlist:item:error` — player write-back of a playback error.
- `playlist:item:duration` — player write-back of a duration.
- `playlist:item:title` — player write-back of a title.

The resolver/duration/thumbnail jobs currently fill duration and title
server-side, so the write-backs are not needed by the shipped UI.

Two client helpers also have no caller:

- `usePlaylist.renameItem` and its `PATCH /api/rooms/{id}/playlist/items/
  {itemId}` call: no UI offers a rename control (the server reducer and route
  exist and are used by nothing in this app).
- `usePlaylist.addLocalFile`: the local-share flow calls
  `addPlaylistLocal` directly from `useLocalShare` instead.

---

## 13. Error surface cheat sheet

| UI place | Mechanism | Examples |
| --- | --- | --- |
| Under the add input | `addError` (`role="alert"`) | SSRF text, `The playlist is full.`, `You are not allowed to change the playlist.` |
| Import dialog | `previewError` / `importError` (`role="alert"`) | `rate_limited`, `preview_not_found`, `invalid_payload`, SSRF |
| Inline share lines | `shareError` / `abrError` | `File is empty.`, `Only video or audio files can be shared.`, `Could not queue the file.` |
| Toast | `useRoomActionToast` → `notifyFailure` | row actions (remove/retry/move/rename), `description` from `ApiError.message` |
| Toast (socket) | `useRoomErrorToast` | every `room:error`, e.g. `room_not_found` navigates away |
