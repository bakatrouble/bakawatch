# Playlist components

Source: `web/app/components/playlist/PlaylistPanel.vue` (+ `PlaylistPanel.css`),
`PlaylistRowActions.vue`, `PlaylistImportDialog.vue`, `LocalFilePicker.vue`,
`MediaTester.vue` (documented with the landing page in
[landing-docs.md](landing-docs.md)), `MediaUnsupportedView.vue`.

Supporting logic lives in `web/app/composables/usePlaylist.ts` (controller),
`playlistMessages.ts` (parsing and row description), `playlistImport.ts`
(selection helpers), `playlistDrag.ts` (thumbnail + pointer reorder) and
`useLocalShare.ts` (local-file provider). These are documented in
[../../logic/composables-playlist.md](../logic/composables-playlist.md) and
[../../logic/composables-media.md](../logic/composables-media.md); this file
records what the components call and render.

## Data flow

```mermaid
flowchart LR
    page["Room.vue"] -->|"controller + share"| panel["PlaylistPanel"]
    panel -->|"add / move / remove ..."| rest["REST /api/rooms/{id}/playlist/*"]
    panel -->|"playlist:preview"| ws["RoomSocket"]
    ws -->|"playlist:preview:result"| ctrl["usePlaylist controller"]
    ws -->|"room:snapshot"| store["room store"]
    store -->|"panelItems"| page
    page -->|"items prop"| panel
    rest -.->|"server fans out room:snapshot"| ws
```

The panel never renders from REST answers: every mutation's visible effect comes
from the next `room:snapshot`, delivered as the `items` prop.

Room-scoped state follows the room id. `usePlaylist` clears its preview, import,
and add feedback when the room changes, and ignores a `playlist:preview:result`
that answers no request of its own, so a late reply cannot reopen the import
dialog on the new room. The import and add answers of a room being left are not
applied to the new one.

A pending preview ends in two ways besides its answer. A `room:error` counts as
the preview's answer only when its code is one a preview can produce
(`isPreviewRoomError`: `invalid_payload`, `ssrf_blocked`, `preview_timeout`,
`resolve_failed`, `not_a_playlist`, `rate_limited`); `room:error` has no request
id, so other codes reach only the room page. A `reconnecting` or `closed` socket
status (`RoomSocket.onStatus`, which the room pages do not share with
`onStatusChange`) ends the wait with "Preview did not arrive. Try again.". `useLocalShare` clears its restore candidates and notice
on a room change and reads the new room's persisted handles; its async reads
check the room id again before they write.

## `PlaylistPanel.vue`

Purpose: the room playlist — add form (mutating roles only), local-share
buttons, restore prompt, the row list with ingest status, the import dialog.

Props:

| Prop | Type | Meaning |
| --- | --- | --- |
| `items` | `PlaylistSnapshotItem[]` | rows, current item first (store `panelItems`) |
| `canMutate` | `boolean` | owner/co-host: shows the forms and row actions |
| `controller` | `PlaylistController` | `usePlaylist` instance owned by the page |
| `share` | `LocalShareController \| null` (optional) | `useLocalShare` instance or null |
| `loading` | `boolean` (optional) | the room's first snapshot is pending: the empty list shows loading rows, not "No items yet." |

Emits: none ("snapshot fan-out refreshes the list, so the panel emits no change
events", per the comment). Exposes: nothing.

Children: `PlaylistImportDialog`, `PlaylistRowActions`, `DropdownMenu`,
`Input`, `Button`, icons from `@lucide/vue`.

Composables/helpers: `usePlaylistDrag` (rows, drag state, pointer handlers),
`thumbnailForItem`, `isPlaylistLink`, `describePlaylistRow`, `originalMediaLink`.

### Script state and computed

- `const { rows, dragId, canDrag, bindRow, onPointerDown } = usePlaylistDrag({ canMutate, items, moveItem })`
  — `items` and `canMutate` are getters over props; `moveItem` calls
  `controller.moveItem`.
- `addUrl = ref('')` — the Media URL field.
- `copiedId = ref<string | null>(null)` — row whose URL was just copied.
- `addError` = `controller.addError`.
- Share-derived: `shareBusy` (`share.sharing`), `shareError`
  (`share.shareError`), `restoreList` (`share.restoreCandidates`),
  `restoreMessage` (`share.restoreNotice`), `regrantBusy` (`share.regranting`).
  Each falls back to `false` / `''` / `[]` when `share` is absent.

### Functions

- `onAdd(): Promise<void>` — the add-form submit. If `isPlaylistLink(addUrl)`
  (an http(s) URL with a non-empty `list=` query parameter) it calls
  `controller.requestPreview(url)` and returns; the import dialog opens from
  the controller state. Otherwise `await controller.addUrl(addUrl)` and clears
  the input on success. `addUrl` trims inside the controller.
- `onShare()` — `void props.share?.pickAndShare()` (opens the file picker when
  the browser supports it, shares otherwise; no-op without `share`).
- `onRegrant()` — `void props.share?.regrantAccess()` (re-requests permission
  for persisted file handles after a reload).
- `displayUrl(item)` — `sourceUrl` when non-empty, else `playableUrl`.
- `shortUrl(item)` — `displayUrl` without a leading `http(s)://` and optional
  `www.`.
- `copyUrl(item): Promise<void>` — writes `displayUrl` to
  `navigator.clipboard`; on success sets `copiedId = item.id`, on failure
  `copiedId = null`. No timer: the check icon stays until another copy attempt
  or a re-render with a different item (the flag is not reset by watch).
- `rowLabel(item)` — `describePlaylistRow(item).label`.
- `rowThumbnail(item)` — `null` unless `describePlaylistRow(item).showThumbnail`
  (ready only); otherwise `thumbnailForItem(item)` (server frame, else a
  YouTube `mqdefault` image, else null).

### User actions

| Element | Condition | Effect |
| --- | --- | --- |
| Media URL input + "Add Media" (submit) | `canMutate`; button disabled on blank input | `onAdd` → WS `playlist:preview` for playlist links, else `POST /api/rooms/{id}/playlist/items` |
| "Share Local File" | `canMutate`, `share` present, not sharing | `onShare` → picker, `POST .../items/local`, `local-media:ready` |
| "Re-grant file access" | restore candidates exist | `onRegrant` |
| Row pointer down / move / up | draggable row (`canMutate` and index ≠ 0) | reorder preview; on release `POST .../items/{itemId}/move` with the final index |
| Media link | `sourceUrl` is http(s) | opens the original page in a new tab |
| Copy button | row has a URL | `copyUrl` |
| Row action buttons | `canMutate` | see `PlaylistRowActions` below |

Drag details come from `usePlaylistDrag`: a 4 px vertical threshold starts the
drag, the head row (index 0) is pinned and not draggable, pointer starts on
`button, a, input, textarea, select` are ignored, other rows slide with a 200 ms
FLIP transition, the dragged row is clamped inside the list, and on release a
`moveItem(id, finalIndex)` is sent only when the index changed. The optimistic
order stays until the server snapshot shows the new order; a refused move
(`moveItem` resolves `false`) drops it at once, so the list shows the server's
order again. A new server order also drops it when no drag is active.

### Rendering

- Add form only when `canMutate`: URL input (`type="url"`,
  `aria-label="media url"`), plus-button; `addError` below in `role="alert"`;
  then the share fieldset (Share button).
- `PlaylistImportDialog` is always rendered (it self-opens from controller
  state).
- Share error lines in `role="alert"`.
- Restore block when `canMutate && share`: notice and the candidate filenames,
  with the re-grant button; otherwise just the notice when present.
- List (`ul.playlist-list`) when `items.length > 0`:
  - row class: `playlist-row`, `playlist-row-current` at index 0,
    `cursor-grab active:cursor-grabbing` when draggable, `relative z-20
    shadow-lg` while dragged; `touch-action: none` inline when draggable.
  - `bindRow(item.id, el)` is a function ref; `@pointerdown` calls
    `onPointerDown($event, item.id, index)`.
  - thumbnail (`h-12 w-20`) or film placeholder; a play overlay on index 0.
  - title with a `live` badge when `item.isLive`; author line;
  - URL line: an `<a>` to `originalMediaLink(sourceUrl)` (new tab,
    `rel="noopener noreferrer"`) or plain text, plus the copy button, plus
    `PlaylistRowActions`;
  - error status line (destructive) or non-ready status with a spinner for
    `resolving`.
- "No items yet." otherwise.

`PlaylistPanel.css` defines those class names with Tailwind `@apply` (comment:
it was extracted because the component would otherwise exceed the old line
cap).

## `PlaylistRowActions.vue`

Purpose: the owner/co-host action group inside one row's URL line.

Props: `item: PlaylistSnapshotItem`, `index: number`, `count: number`,
`controller: PlaylistController`. Emits/exposes: none.

Children: `Button`, `DropdownMenu`, icons.

Functions:

- `reAddMenuItems()` — one dropdown item "Re-add and advance", disabled when
  `item.sourceUrl === ''` or `index >= count - 1` (nothing to advance into),
  `onSelect: reAddAndAdvance`.
- `reAddAndAdvance(): Promise<void>` — returns on an empty source; awaits
  `controller.addUrl(item.sourceUrl)` and only if it succeeds calls
  `controller.advanceItem(item.id, 'skip')`. The source is appended to the end
  of the queue (single-URL add) and the current item is then skipped; a refused
  add leaves the current item playing.

Template branches:

| Row state | Controls |
| --- | --- |
| `ingestStatus === 'error'` | Retry (`controller.retryItem`) and Remove (`controller.removeItem`) |
| `ingestStatus === 'ready'` with a source URL, index 0 | Refetch (`controller.retryItem`) + Skip (`advanceItem(id,'skip')`, disabled when no next item) + "More advance options" dropdown (re-add) |
| `ingestStatus === 'ready'` with a source URL, other rows | Refetch + Remove |
| resolving, refreshing, unknown, index 0 | Skip + "More advance options" dropdown |
| resolving, refreshing, unknown, other rows | Remove |

Remove is `DELETE /api/rooms/{id}/playlist/items/{itemId}`; retry is
`POST .../items/{itemId}/retry`; refetch reuses that same endpoint to send a
ready item back to `resolving` so the resolver runs again on its source (local
rows have no source URL and no refetch); skip is WS `playlist:advance
{itemId, reason:'skip'}`; all go through the controller, whose failures raise
the page's room-error toast (the add form uses the inline `addError` instead).

## `PlaylistImportDialog.vue`

Purpose: choose entries from a playlist preview and import them.

Props: `controller: PlaylistController`. Emits/exposes: none.

Children: `Dialog`, `Button`, `LoadingRows`, `<input type="checkbox">`, `<img>`.

Controller state aliased into local consts (the controller object is not
reactive; its refs are): `preview`, `previewPending`, `previewError`,
`importResult`, `importPending`, `importError`. Local: `selected = ref<string[]>([])`.

Computed:

- `entries` — `preview.entries` or `[]`.
- `open` — `previewPending || preview !== null || previewError !== ''`. The
  dialog is open while a preview loads, is shown, or failed; it is not
  dismissible while `previewPending` (`:dismissible="!previewPending"`).

Watch `preview.previewId` → `selected = selectableEntryIds(entries)` (every
importable entry pre-checked on a fresh preview).

Functions:

- `selectAllEntries()` — `selected = selectableEntryIds(entries)`.
- `onToggle(entryId, event)` — reads `event.target.checked` and replaces
  `selected` with `toggleSelected(selected, entryId, checked)`.
- `onImport(): Promise<void>` — returns without a preview; awaits
  `controller.confirmImport(preview.previewId, [...selected])`. The controller
  sends `POST /api/rooms/{id}/playlist/import {previewId, entryIds}` and stores
  the per-entry outcome in `importResult`.
- `dismiss()` — clears `selected` and calls `controller.clearPreview()` (drops
  preview, result, pending and error state so the next Add Media starts clean).
- `onOpenChange(next)` — on close calls `dismiss()` (Cancel, close control,
  Escape, overlay all arrive here).

Template: loading skeletons while pending; error line; when a preview exists: a
"truncated" note (shows `entries.length` and, when known, `totalCount`), "Select
all" plus "N selected", a scrollable list of entries with checkbox (disabled for
`duplicate`, `unavailable !== null`, or while pending), optional thumbnail,
title, and a reason ("already in playlist" or the unavailability text);
`importError`; and a result line "Added N, skipped N, failed N.". Footer (only
with a preview): Cancel and "Import (N)" (disabled at zero or while importing).

The file comment mentions sending `playlist:import`; the code sends the REST
import instead. The preview itself is requested over the socket
(`playlist:preview`), and its answer arrives as `playlist:preview:result`.

## `LocalFilePicker.vue`

Purpose: the hidden `<input type="file">` used as the fallback picker when the
File System Access API is unavailable. Mounted once on the room page.

Props/emits/exposes: none.

Module functions (`composables/localMediaFiles.ts`): `registerFileInput(open)` —
registers this component's `open` so `pickLocalMediaFile()` can use it.

Local state: `input = ref<HTMLInputElement | null>`, `settle` (pending promise
resolver), `unregister`.

Functions:

- `finish(files)` — resolves the pending promise with `files` and clears
  `settle`.
- `open(accept, multiple): Promise<File[]>` — returns `[]` without an element;
  sets `accept`/`multiple`, resets `value` (so picking the same file fires
  `change` again), returns a promise that calls `el.click()`; a previous pending
  call is finished with `[]` first.
- `onChange()` — `finish(Array.from(input.files ?? []))`.
- `onMounted` — `unregister = registerFileInput(open)`.
- `onBeforeUnmount` — calls `unregister`, then `finish([])` so a waiting caller
  resolves.

Template: `<input ref="input" type="file" hidden @change="onChange" @cancel="finish([])">`.
No network of its own; the picked files are used by `useLocalShare`.

## `MediaUnsupportedView.vue`

Purpose: full-page card shown by the embed page when the room could not be
created from the `?media=` seed.

Props: `roomId: string`, `mediaUrl?: string | null`. Emits/exposes: none.

Children: none. No script functions (only `defineProps`).

Renders the heading "Media URL not supported", an explanation (public http(s)
media link, or open an existing room without a new media seed), the room id and,
when present, the media URL. Styling is a full-height centred card.
