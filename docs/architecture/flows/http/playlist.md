# Playlist endpoints

`POST /api/rooms/{id}/playlist/items`, `POST /api/rooms/{id}/playlist/items/local`,
`PATCH /api/rooms/{id}/playlist/items/{itemId}`,
`DELETE /api/rooms/{id}/playlist/items/{itemId}`,
`POST /api/rooms/{id}/playlist/items/{itemId}/retry`,
`POST /api/rooms/{id}/playlist/items/{itemId}/move`,
`POST /api/rooms/{id}/playlist/import`.

These seven mutations replaced the old socket messages; the socket keeps only
`playlist:select` (always rejected with `selection_locked`), `playlist:advance`, and the
player write-backs (`playlist:item:error`, `playlist:item:duration`, `playlist:item:title`).
The reducers are the same pure functions both paths ran.

All seven are inside the session layer, use
`PlaylistState { store, ws_config, hub: Option<RoomHub> }`, and have no rate-limit layer.
Every request body nests the optional anonymous pair as `identity`; when a session is present
the pair is ignored. `hub` is `Some` in production.

## Shared pipeline

`crates/realtime/src/playlist/rest`:

1. **Decode** (`crates/api/src/routes/playlist/mod.rs:decode_body`): the handler takes
   `Option<Json<Value>>`, so the body is effectively required; an absent body or a shape
   mismatch is `400 invalid_payload`.
2. **Load and authorize** (`auth.rs:load_and_authorize` → `authorize_playlist_mutation`):
   - `store.live.get_state(room_id)`; unknown room → `404 room_not_found`, store error →
     `500 internal_error`;
   - caller = session account, else `Anonymous {userId, userSecret}` when both are non-blank,
     else `403 unauthorized` ("authentication required: log in or provide the anonymous
     identity pair");
   - an anonymous pair is verified with `store.live.identity_hash` + argon2id; mismatch →
     `403 unauthorized` ("anonymous identity does not match this room");
   - role = `owner` when the caller id equals `owner_id`, else the participant row's role,
     else `room_security.default_join_role`;
   - `can_mutate(Room, role)` (`crates/realtime/src/room/gate.rs`) must pass; otherwise
     `403 unauthorized` ("owner or moderator role required for playlist mutations").
3. **Apply** (`mutation.rs:mutate`): `PlaylistCtx {actor_id, now_ms, playlist_limit,
   action_log_limit}` from `WsConfig`; the op mutates the state and may return a
   `FollowUp {item_id, url, name}`.
4. **Persist and fan out** (`persist.rs:update_and_fanout`): the fenced CAS write (which
   also publishes the merged record on the Valkey channel `room:{id}:state`) then one
   `room:snapshot` to the room (`FanoutEvent::room`).
5. **Follow-up resolve** (`persist.rs:finish_resolve`) when the op asked for it: run the T19
   resolver synchronously (`resolve::live::run_resolver`), mint every upstream URL
   (`resolve::mint::finalize_resolve` — proxy tokens, captions, audio, thumbnail), apply the
   outcome with `playlist::cmd::apply_resolved` or `apply_resolve_error`, then
   `update_and_fanout` again. An empty source URL (local file) skips the run.

Error mapping (`crates/api/src/routes/playlist/mod.rs:error_response`):
`invalid_payload` → 400, `room_not_found`/`item_not_found`/`preview_not_found` → 404,
`playlist_limit` → 409, `playlist_preview_required` → 409, `ssrf_blocked` → 400 (detail is
the public gate reason), `unauthorized` → 403, otherwise `internal_error` → 500.

---

## POST /api/rooms/{id}/playlist/items

Queue a remote URL.

- **Request**: `AddUrlRequest {url, name?, identity}`.
- **Responses**: `201` with the created `PlaylistItem` (the item as it stands after the
  resolve follow-up). Problems: `400 invalid_payload`, `400 ssrf_blocked`, `403
  unauthorized`, `404 room_not_found`, `409 playlist_limit`, `409
  playlist_preview_required`, `500 internal_error`.

Chain (`crates/api/src/routes/playlist/add.rs:add_url_handler`):

1. `normalize_pasted(req.url.trim(), &serve.jellyfin)` — a configured Jellyfin link is
   stored, logged, and resolved as its key-free item-page link; an unsupported keyed form is
   `invalid_payload`.
2. `names_collection(&url, &serve.jellyfin)` — a Jellyfin series or season link answers
   `409 playlist_preview_required` instead of being added as one item.
3. `mutate(..., op = add_resolving)`:
   - blank URL → `BadPayload`;
   - `playlist.len() >= max(room_playlist_limit, 1)` → `Limit`;
   - `assert_public_http_url_resolved_with_allowlist(url, SystemDns, allowlist)` — the SSRF
     gate; failure → `Ssrf(reason)`;
   - push an item with id `item-{structural_revision}`, name = `name` (non-blank) or the URL,
     `sourceKind: remote_url`, `ingestStatus: resolving`, and one `playlist.add` action-log
     entry `{itemId, url}`;
   - return the item id plus a `FollowUp` so the item is resolved before the response.
4. The response serializes the item found in the post-resolve state.

Store: room state read/write; proxy tokens minted during the resolve (Valkey
`media:proxy:{token}` and the by-URL index, 7-day sliding TTL). WS: `room:snapshot` after
the first save and another after the resolve. Background: none for this item — the resolve
is awaited. If the room has no hub (tests) the resolve still runs; only fan-out is skipped.

Web: `addPlaylistUrl` → `usePlaylist.addUrl` → the "Add media" form in
`web/src/components/playlist/PlaylistPanel.vue` and `PlaylistRowActions.vue`
("Re-add and advance"). A `playlist-preview-required` answer makes the UI call
`requestPreview` (WS `playlist:preview`) instead.

```mermaid
sequenceDiagram
  autonumber
  participant P as PlaylistPanel
  participant A as API add_url_handler
  participant R as rest mutation
  participant DB as room store
  participant M as resolver and mint
  participant H as Hub
  P->>A: POST playlist items url
  A->>A: normalize Jellyfin and names_collection check
  A->>R: mutate add_resolving
  R->>DB: get_state
  R->>R: authorize owner or moderator
  R->>R: SSRF gate and limit check
  R->>DB: CAS write
  R->>H: room:snapshot
  R->>M: run_resolver and mint
  M->>DB: CAS write resolved item
  R->>H: room:snapshot
  A-->>P: 201 PlaylistItem
```

---

## POST /api/rooms/{id}/playlist/items/local

Queue a file held by the provider browser (no upload).

- **Request**: `AddLocalRequest {localMediaId, name, mimeType, sizeBytes, durationSeconds?,
  identity}`.
- **Responses**: `201 PlaylistItem`. Problems: `400 invalid_payload`, `403 unauthorized`,
  `404 room_not_found`, `409 playlist_limit`, `500 internal_error`.

Chain (`crates/api/src/routes/playlist/add.rs:add_local_handler`):

1. `parse_add_local` (`crates/realtime/src/playlist/local.rs`): `localMediaId` must be a
   36-character `8-4-4-4-12` hex uuid; `name` passes `sanitize_media_title` (rejects
   `javascript:`/`data:`, strips control and bidi format characters and `<>"'\``, collapses
   whitespace, max 256); `mimeType` trimmed, 1–128 chars; `sizeBytes` 1..=1 TiB;
   `durationSeconds`, when present, finite, > 0, ≤ 24 h.
2. `mutate(..., op = add_local)`: limit check, push an item with id `item-{revision}`,
   `sourceKind: local_file`, `playbackMode: relay`, `ingestStatus: resolving`, and extras
   `localMediaId`, `localOriginUserId` (the caller), `localMimeType`, `localSizeBytes`,
   `durationSeconds`; one `playlist.add` entry `{itemId, localMediaId}`.
3. No resolve follow-up: the item stays `resolving` until the provider announces the file
   with the WS message `local-media:ready`, whose handler calls
   `crates/realtime/src/playlist/local.rs:apply_local_ready` (flips the first matching item
   to `ready`, sets `playableUrl` to `/api/media/local/{localMediaId}`, bumps the revision,
   logs `playlist.resolve`) and fans out `room:snapshot` from the socket path.

Store: room state read/write. WS: `room:snapshot`. Background: none from this handler.
Web: `addPlaylistLocal` → `usePlaylist.addLocalFile`, called by
`web/src/composables/useLocalShare.ts` (the provider announces the file first) and
`useLocalAbr.ts`; `web/src/components/playlist/LocalFilePicker.vue` is the file picker UI.

---

## PATCH /api/rooms/{id}/playlist/items/{itemId}

Rename an item.

- **Request**: `RenameRequest {name, identity}`; a blank name is `invalid_payload`.
- **Responses**: `200 PlaylistStateResponse {roomId, state: {playlist, position,
  structuralRevision}}`. Problems: `400 invalid_payload`, `403 unauthorized`, `404
  room_not_found`/`item_not_found`, `500 internal_error`.
- Chain: `crates/api/src/routes/playlist/edit.rs:rename_handler` → `cmd::rename` (sets the
  name, bumps `structuralRevision`, updates `updatedAt`, logs `playlist.rename`) →
  `update_and_fanout`. No resolve.
- Web: no caller. The client helper `renamePlaylistItem`
  (`web/src/api/http/playlist.ts`) is exported and unused; no UI rename control exists.

---

## DELETE /api/rooms/{id}/playlist/items/{itemId}

Remove an item.

- **Request**: `PlaylistAuthBody {identity}` (body required, `{}` is valid).
- **Responses**: `200 PlaylistStateResponse`. Problems: `400 invalid_payload`, `403
  unauthorized`, `404 room_not_found`/`item_not_found`, `500 internal_error`.
- Chain: `edit.rs:remove_handler` → `cmd::remove`: locate the item (`NotFound` otherwise),
  remove it; when the removed item was the head, reset the timeline (anchor 0, monotonic
  server clock, SponsorBlock state and shared pointers cleared); log `playlist.remove`.
- Web: `removePlaylistItem` → `usePlaylist.removeItem` → remove button in
  `PlaylistRowActions.vue`.

---

## POST /api/rooms/{id}/playlist/items/{itemId}/retry

Reset an item to `resolving` and run the resolver again.

- **Request**: `PlaylistAuthBody {identity}`.
- **Responses**: `200 PlaylistStateResponse`. Problems: `400 invalid_payload`, `403
  unauthorized`, `404 room_not_found`/`item_not_found`, `500 internal_error`.
- Chain: `edit.rs:retry_handler` → `cmd::retry_reset` (status `resolving`, clears
  `ingestError` and `error`, logs `playlist.retry`), then a `FollowUp` built from the item's
  `source_url` and name → `finish_resolve` (resolve, mint, apply, save, fan out). An item
  with no source URL (a local file) stays `resolving`; the provider's
  `local-media:ready` completes it.
- Note: the retry doc comment in the openapi says the resolver runs again; for local files
  it does not (no URL) and the item waits for the provider.
- Web: `retryPlaylistItem` → `usePlaylist.retryItem` → retry button in
  `PlaylistRowActions.vue`.

---

## POST /api/rooms/{id}/playlist/items/{itemId}/move

Move an item to a new index.

- **Request**: `MoveRequest {toIndex: u64, identity}`. The item's own id is the source.
- **Responses**: `200 PlaylistStateResponse`. Problems: `400 invalid_payload`, `403
  unauthorized`, `404 room_not_found`/`item_not_found`, `500 internal_error`.
- Chain: `edit.rs:move_handler`: find the source index (`item_not_found` when absent),
  `usize::try_from(to_index)` (`invalid_payload` on overflow), then `cmd::reorder`:
  out-of-range start or destination → `OutOfRange` (`invalid_payload`), remove/insert,
  reset the timeline when the head changed, log `playlist.reorder {from, to}`.
- Web: `movePlaylistItem` → `usePlaylist.moveItem` → up/down buttons in
  `PlaylistPanel.vue` (`moveItem` wired through `playlistDrag.ts`). No drag and drop.

---

## POST /api/rooms/{id}/playlist/import

Add entries of a stored preview to the playlist.

- **Request**: `ImportRequest {previewId, entryIds: string[], identity}`.
- **Responses**: `200 ImportResponse {outcome: {added: [{entryId, itemId}], skipped: [{entryId,
  reason}], failed: [{entryId, reason}]}}`. Problems: `400 invalid_payload`, `403
  unauthorized`, `404 room_not_found`/`preview_not_found`, `500 internal_error`.

Chain:

1. `crates/api/src/routes/playlist/import.rs:import_handler` validates the payload through
   `playlist::import::parse_import_payload_value` (non-blank `previewId`, entry ids an array
   of non-empty strings; an envelope `type` is filled in for the parser).
2. `mutation.rs:import_preview`: `load_and_authorize`, then `load_import_preview`:
   `store.live.preview_json(preview_id)`; missing → `preview_not_found`; a record whose room
   or caller differs → `403 unauthorized` ("preview belongs to another room or caller").
3. `crates/realtime/src/playlist/import.rs:import_entries`, in request order:
   - unknown entry id → `skipped` `unknown_entry`;
   - canonical URL already in the live playlist or an earlier entry of this import →
     `skipped` `duplicate`;
   - no free slot (`playlist_limit`) → `skipped` `playlist_limit`;
   - entry flagged unavailable in the preview → `failed` with that reason;
   - otherwise `add_resolving` (the SSRF gate still applies per entry; a rejection is
     `failed`), then stamp `importedFromPlaylistId` on the item and on its log entry.
4. `update_and_fanout`, then `head_follow_up`: when the queue head is a lazy remote item it is
   resolved synchronously (it plays next), then every remaining lazy remote item is
   enqueued on the process-wide paced resolve queue (`hub.resolve_queue()`), so a series
   import resolves in the background instead of waiting for playback.

Store: room state read/write, preview record read, proxy tokens minted by the resolves.
WS: one `room:snapshot` per save, plus a snapshot from each queued resolve when it lands.
Background: one `ResolveJob` per remaining lazy item (`crates/realtime/src/hub/playlist.rs`
`ResolveJob`), each paced by `REALTIME__RESOLVE_QUEUE_DELAY_MS`; a job publishes its
resolved snapshot and may spawn the duration probe and thumbnail jobs (see
[background-jobs.md](background-jobs.md)).

Web: `importPlaylist` → `usePlaylist.confirmImport` →
`web/src/components/playlist/PlaylistImportDialog.vue` (one checkbox per entry). The preview
itself came from the socket (`playlist:preview` → `playlist:preview:result`), not from HTTP.

```mermaid
sequenceDiagram
  autonumber
  participant D as PlaylistImportDialog
  participant A as API import_handler
  participant R as import_preview
  participant DB as room store
  participant Q as resolve queue
  participant H as Hub
  D->>A: POST playlist import previewId entryIds
  A->>R: import_preview
  R->>DB: get_state and preview_json
  R->>R: authorize owner or moderator and caller binding
  R->>R: import_entries per entry
  R->>DB: CAS write
  R->>H: room:snapshot
  R->>R: resolve head synchronously
  R->>Q: enqueue other lazy items
  A-->>D: 200 ImportResponse
  Q->>DB: resolve job CAS write
  Q->>H: room:snapshot
```
