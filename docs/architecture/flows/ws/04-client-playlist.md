# Client → server: playlist commands and preview

Sources: `crates/schema/src/shared/playlist/{command,import}.rs`,
`crates/ws/src/inbound/playlist.rs`,
`crates/realtime/src/playlist/{cmd,advance,player_writeback,preview}.rs`,
`crates/realtime/src/resolve/live.rs`, `crates/realtime/src/hub/{playlist,preview}.rs`,
`crates/realtime/src/room/gate.rs`,
`web/src/composables/{usePlaylist,playlistMessages}.ts`.

Five queue/write-back commands plus one preview request. The five commands
share `handle_playlist`; the preview has its own handler.

Queue commands the web client used to send for add/reorder/rename/remove/retry
moved to REST (`POST/PATCH/DELETE /api/rooms/{id}/playlist/...`), so the socket
surface is: select, advance, and the three player write-backs.

## Shared command path

```mermaid
sequenceDiagram
    participant C as Client
    participant R as "dispatch::router::Router"
    participant H as "inbound::playlist::handle_playlist"
    participant P as "hub::playlist::run_playlist_command"
    participant L as "resolve::live::begin_playlist_live"
    participant Q as "resolve queue"
    participant F as "Fanout"
    C->>R: playlist:*
    R->>R: gate::authorize (Mutate for select and item:*)
    R->>H: RouteOutcome::Playlist
    H->>H: build PlaylistCommand from the typed variant
    H->>H: authorize_advance for playlist:advance
    H->>P: run_playlist_command(cmd, room, actor, can_mutate)
    P->>L: begin_playlist_live -> update_room -> apply_sync_op
    L-->>P: saved state + SyncOutcome
    alt SyncOutcome::Resolve
        P->>Q: enqueue ResolveJob
    end
    P->>F: room:snapshot to room
    P-->>H: direct events (errors)
    H-->>C: send_values direct (room:error)
    Q->>F: later room:snapshot, or room:error to the actor
```

`handle_playlist` (`crates/ws/src/inbound/playlist.rs`):

1. Room = envelope slug else the socket's joined room; `None` →
   `invalid_payload`.
2. `actor` = `sock.user_id`; `actor_opt` is `None` for an empty id.
3. `playlist_command_from_message(msg)` maps the typed variant to a
   `PlaylistCommand`; a mismatch answers `PlaylistCmdError::BadPayload.event()`
   (`room:error` / `invalid_payload`).
4. `playlist:advance` only: `authorize_advance(sock.role, reason)` — `skip`
   needs `can_mutate`, `ended` passes for every role, unknown reasons cannot
   reach here (serde rejects them) and would be `false`. Failure →
   `room:error` / `unauthorized`.
5. `can_mutate(sock.session_kind, sock.role)` is threaded into the reducer.
6. `hub::playlist::run_playlist_command`:
   - `resolve::live::begin_playlist_live` → `backend.update_room(room, |state|
     apply_sync_op(state, cmd, ctx, can_mutate))`;
   - the reducer result is `SyncOutcome::Done` or `SyncOutcome::Resolve { item_id, url, name }`;
   - `room:snapshot` is published to the room whenever the reducer returned
     `Ok` — a no-op advance (stale `itemId`, last item) therefore republishes
     an unchanged snapshot;
   - `Resolve` enqueues a `ResolveJob` on the process-wide paced queue
     (`resolve_queue_delay_ms`, env `REALTIME__RESOLVE_QUEUE_DELAY_MS`), which later runs
     `hub::playlist::run_resolve_job` → `resolve::live::finish_playlist_resolve`:
     the saved snapshot goes to the room; a failed store step produces
     `room:error` / `internal` targeted at the actor
     (`FanoutEvent::room_target`).
7. Any direct events (the reducers' `room:error`) are sent on the sender's
   socket; an empty vector means success with nothing direct.

Store: one CAS update per command (plus the resolve job's own update). Bumps
`structuralRevision`, `updatedAt`, appends one action-log entry
(`PlaylistCtx` with `playlist_limit` and `action_log_limit` from `WsConfig`).

## `playlist:select`

| Field | Type | Meaning |
| --- | --- | --- |
| `index` | u64? | defaults to `0`; never read |

- Hops: `inbound/playlist.rs::handle_playlist` → `hub/playlist.rs::run_playlist_command` → `resolve/live.rs::begin_playlist_live` → `apply_sync_op`.
- Gate: mutate. Bucket: none.
- Reducer: `apply_sync_op` → `PlaylistCommand::Select` →
  `Err(PlaylistCmdError::SelectLocked)` unconditionally. The error is mapped by
  `PlaylistCmdError::event()` to `room:error` / `selection_locked` on the
  sender. No store write (the mutation returns `Err` before the CAS).
- Why it exists: the playlist is a queue; row clicks must never switch the
  playing item. Only `playlist:advance` moves it. The type stays registered so
  a sender gets `selection_locked`, not `invalid_payload`.
- Web: no sender (`usePlaylist.ts` documents the removal); the panel's skip
  button calls `playlist:advance`.

## `playlist:advance`

| Field | Type | Meaning |
| --- | --- | --- |
| `itemId` | string | the item the sender believes is current |
| `reason` | `"skip"` \| `"ended"` | serde enforces the spelling |

- Hops: `handle_playlist` → `run_playlist_command` → `begin_playlist_live` → `apply_sync_op` → `playlist/advance.rs::advance` → `playlist/cmd.rs::touch` (and `reset_timeline`).
- Gate: not role-gated in the router (`op_class_for` returns `None`); the
  reason split runs in `handle_playlist` (step 4). Bucket: none.
- Reducer (`advance`, `crates/realtime/src/playlist/advance.rs`):
  1. `itemId` ≠ the current (index 0) item → `AdvanceOutcome::Noop` (stale or
     duplicate report; no error, no write).
  2. Fewer than two items → `Noop` (the last item is never removed).
  3. `skip` → requires `can_mutate`, else `Unauthorized`.
  4. `ended` → when the item has a known duration, the room's own projection
     (`projected_ms`, already capped at the duration) must be at least
     `duration - ENDED_TOLERANCE_MS` (1 500 ms), else `Unauthorized`; with an
     unknown duration only a member with `can_mutate` may advance.
  5. Remove the head, unpause, `reset_timeline` (anchor 0, monotonic
     `serverNowMs`, clear SponsorBlock state and pointers), log
     `playlist.advance` with `{itemId, reason}`.
  6. The new head may be a lazy remote item (`resolving` with a source URL):
     `SyncOutcome::Resolve` queues its resolver run.
- Errors: `unauthorized` (both the transport check and the op), `invalid_payload`
  (a `reason` that serde cannot decode), `room_not_found`, `internal`. A stale
  or unknown `itemId` is a silent no-op, not an error.
- Result: `room:snapshot` to the room; after the resolve, another
  `room:snapshot` (or `room:error internal` to the actor).
- Web: `usePlaylist.advanceItem(itemId, reason)` for the skip button, and
  `useRoomPlayback.sendAdvanceEnded(itemId)` from the player when media ends.
  Both are allowed for guests (`ended`) — the latter is gated only on
  connected + snapshot seen.

## `playlist:item:error`

| Field | Type | Meaning |
| --- | --- | --- |
| `itemId` | string | item to mark |
| `error` | string | player error text, stored verbatim |

- Hops: `handle_playlist` → `run_playlist_command` → `begin_playlist_live` → `apply_sync_op` → `playlist/player_writeback.rs::item_error`.
- Gate: mutate. Bucket: none.
- Reducer (`player_writeback::item_error`): `find(itemId)` → `item_not_found`
  when absent; sets `ingestStatus = "error"` and `ingestError`, logs
  `playlist.item_error` with `{itemId, error}` (a resolver write-back: bumps
  `structural_revision` like any playlist change, so the room row and the item's Valkey key are written). Retry resets both.
- Result: `room:snapshot` to the room (the row shows the failure and offers retry).
- Web: `useRoomPlayback.sendItemError`, from `RoomPlayer` on the HTML path
  (`onMediaError`, which runs after the source's own CORS retry gave up) and
  from `YoutubeIframePlayer` on an IFrame error. Owner or moderator only; not
  sent while the snapshot already shows the item `error`.

## `playlist:item:duration`

| Field | Type | Meaning |
| --- | --- | --- |
| `itemId` | string | item to stamp |
| `durationSeconds` | number? | preferred |
| `durationMs` | number? | accepted alias |
| `duration` | number? | accepted alias |

- Hops: `handle_playlist` → `run_playlist_command` → `begin_playlist_live` → `apply_sync_op` → `player_writeback.rs::item_duration`.
- Gate: mutate. Bucket: none.
- The first present of `durationSeconds`, `durationMs`, `duration` is used with
  no unit conversion (`apply_sync_op`). Missing → `invalid_payload`; a
  non-finite or negative value → `invalid_payload` (`item_duration`).
- Reducer writes the durable `durationSeconds`, bumps, logs
  `playlist.item_duration` with `{itemId, durationSeconds}`.
- Duration here feeds the seek clamp, the `ended` rule, and the progress bar.
- Web: `useRoomPlayback.sendItemDuration`, from the element's `canplay` and the
  IFrame's ready. Owner or moderator, current item only, no live items, no
  known duration, once per item (`web/src/player/item-reports.ts`).

## `playlist:item:title`

| Field | Type | Meaning |
| --- | --- | --- |
| `itemId` | string | item to rename |
| `title` | string | new display name |

- Hops: `handle_playlist` → `run_playlist_command` → `begin_playlist_live` → `apply_sync_op` → `player_writeback.rs::item_title`.
- Gate: mutate. Bucket: none.
- Reducer `item_title` sets `item.name`, bumps, logs `playlist.item_title` with
  `{itemId, title}`. An unknown id → `item_not_found`; an empty title is
  accepted (the reducer does not trim).
- Web: `useRoomPlayback.sendItemTitle`, from the YouTube IFrame's
  `getVideoData().title` only (the HTML path has no title). Owner or moderator,
  current item only, once per item, skipped when equal to the item's name.

### Wire shape

| Field | Type | Meaning |
| --- | --- | --- |
| `type` | `"playlist:preview"` | discriminator |
| `requestId`, `roomId`, `sourceUserId` | strings | envelope |
| `url` | string | playlist URL to enumerate |

### Gate and limits

`OpClass::Mutate` (owner or moderator) plus the `playlist_preview` bucket
(30 cells, 1 per 2 s per `(room, user)`). AsyncAPI describes it as owner or
moderator only; the code agrees.

### Handler chain

```mermaid
sequenceDiagram
    participant C as Client
    participant R as "Router"
    participant H as "inbound::playlist::handle_playlist_preview"
    participant V as "hub::preview::run_preview"
    participant E as "egress SSRF guard"
    participant X as "yt-dlp / Jellyfin"
    participant ST as "store.live preview record"
    C->>R: playlist:preview {url}
    R->>R: playlist_preview bucket, gate
    R->>H: RouteOutcome::PlaylistPreview
    H->>V: run_preview(room, caller, url)
    V->>V: normalize_preview_input
    V->>E: validate_preview_url (DNS resolve + allow list)
    V->>ST: load_room (existing playlist for duplicate flags)
    V->>X: fetch_flat_entries / collection_raw_entries
    V->>V: build_preview_entries (cap, duplicate flags)
    V->>V: mint_thumbnails
    V->>ST: save_preview (TTL 900 s, indexed by room)
    V-->>H: [playlist:preview:result]
    H-->>C: send_values direct to sender
```

1. Room = envelope slug else joined room; `None` → `invalid_payload`.
2. `run_preview` (`crates/realtime/src/hub/preview.rs`):
   - `normalize_preview_input` — a configured Jellyfin link becomes its key-free
     item page link; an unsupported keyed link → `invalid_payload`.
   - `validate_preview_url` — empty → `invalid_payload`; `InvalidUrl` /
     `UnsupportedScheme` → `invalid_payload`; other SSRF refusals →
     `ssrf_blocked` with the guard's reason (`error_event_with_reason`).
   - `backend.load_room` — `None` → `room_not_found`, error → `internal`.
   - Existing room URLs are canonicalized for duplicate detection.
   - `fetch_raw`: a configured Jellyfin series/season through the Jellyfin API
     (`collection_raw_entries`), anything else through
     `YtDlp::fetch_playlist` (yt-dlp `--flat-playlist`). A timeout →
     `preview_timeout` with "playlist enumeration timed out"; other failures →
     `resolve_failed` with the extractor message; a single Jellyfin item link →
     `not_a_playlist`.
   - `build_preview_entries` caps at `REALTIME__PLAYLIST_IMPORT_MAX_ITEMS`
     (`truncated` when cut), flags `duplicate` against the room playlist and
     within the preview, `isLive` is always `false` at this stage.
   - `mint_thumbnails` mints proxy URLs for Jellyfin primary images.
   - `save_preview`: `store.live.preview_put_indexed` writes
     `playlist:preview:{previewId}` (TTL `PLAYLIST_PREVIEW_TTL_SECS` = 900 s)
     and indexes it under the room's preview set in one atomic step.
   - Reply: `playlist:preview:result` on the sender's socket only, carrying
     `previewId`, `truncated`, `totalCount`, and entries without the stored
     URLs.
3. Errors: `invalid_payload`, `ssrf_blocked`, `preview_timeout`,
   `resolve_failed`, `not_a_playlist`, `room_not_found`, `internal`,
   `rate_limited`, `unauthorized`.

### Store reads and writes

`store.live.get_state` (through `backend.load_room`),
`store.live.preview_put_indexed` (preview record + room index), media mint
writes for thumbnails.

### Web client reaction

`usePlaylist.requestPreview(url)` sets `previewPending` and sends the frame;
`onPreviewResult` (`parsePlaylistPreview`) stores the entries and clears the
pending flag. A `room:error` while `previewPending` is attributed to the
preview (`onRoomError` → `previewError`); otherwise the room page's own
`room:error` toast handles it. `confirmImport` then posts
`POST /api/rooms/{id}/playlist/import` with `previewId` + `entryIds` — the
import answer arrives in the REST response, and the room learns the new rows
through the fanned-out `room:snapshot`.
