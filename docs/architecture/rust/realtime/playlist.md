# playlist — reducers, advance, import, local files, player write-backs

Files:

| File | Lines |
| --- | --- |
| `crates/realtime/src/playlist/mod.rs` | 11 |
| `crates/realtime/src/playlist/cmd.rs` | 339 |
| `crates/realtime/src/playlist/advance.rs` | 105 |
| `crates/realtime/src/playlist/import.rs` | 272 |
| `crates/realtime/src/playlist/local.rs` | 238 |
| `crates/realtime/src/playlist/player_writeback.rs` | 90 |

`playlist/mod.rs` declares `advance`, `cmd`, `import`, `local`,
`player_writeback`, `preview`, `preview_jellyfin`, `rest`. Preview and REST
have their own pages ([playlist-preview.md](playlist-preview.md),
[playlist-rest.md](playlist-rest.md)).

All functions here are pure over `RoomState`. Playlist commands bump
`structural_revision`, append one action-log entry, and touch `updated_at`.
Resolver write-backs (`apply_resolved`, `apply_resolve_error`, the player's
`item_error`, the local `ready` flip) append the log entry and touch
`updated_at` through `touch_resolver`, and bump `structural_revision` like
any playlist change. The structure bump is required: clients order the
`room:control` structure frame (which carries the playlist) only by that
counter, so a resolve that left it unchanged let a frame built before the
resolve overwrite the ready item. The store writes the room row (the bumped
counter) and the item's resolved key in one transaction.
The caller persists (fenced CAS write) and fans out `room:snapshot`; the WS
path gates in `dispatch::router`, the REST path authorizes in
`playlist::rest::auth`.

---

## playlist/cmd.rs

### Constants

| Item | Value | Wire meaning |
| --- | --- | --- |
| `PLAYLIST_LIMIT_CODE` | `"playlist_limit"` | Room playlist full. |
| `SSRF_BLOCKED_CODE` | `"ssrf_blocked"` | SSRF gate refusal. |
| `RESOLVE_FAILED_CODE` | `"resolve_failed"` | Resolver failure. |
| `ITEM_NOT_FOUND_CODE` | `"item_not_found"` | Unknown item id. |
| `SELECT_LOCKED_CODE` | `"selection_locked"` | `playlist:select` is not a click-to-play op. |
| `PLAYLIST_MESSAGE_TYPES` | `[&str; 5]`: `playlist:select`, `playlist:advance`, `playlist:item:error`, `playlist:item:duration`, `playlist:item:title` | Types still registered on the socket. |

### Types

| Item | Shape | Notes |
| --- | --- | --- |
| `PlaylistCmdError` | `enum { Limit, Ssrf(String), NotFound, OutOfRange, BadPayload, SelectLocked, Unauthorized }` (`Debug, Clone, PartialEq, Eq`) | `code()` maps: `Limit`→playlist_limit, `Ssrf`→ssrf_blocked, `NotFound`→item_not_found, `SelectLocked`→selection_locked, `Unauthorized`→`gate::UNAUTHORIZED_CODE`, `OutOfRange`/`BadPayload`→`invalid_payload`. `event()` builds the `room:error` value with no retry. |
| `PlaylistCtx<'a>` | `struct { actor_id: Option<&'a str>, now_ms: i64, playlist_limit: u32, action_log_limit: u32 }` | Mutation context; `actor_id = None` for system actions. |

### Functions

| Item | Signature | Behaviour |
| --- | --- | --- |
| `touch` | `pub(crate) fn touch(state, ctx, action: &str, detail: Value)` | `structural_revision += 1`, `updated_at = ctx.now_ms`, append one entry. Shared with `advance` and `local` (via direct calls). |
| `touch_resolver` | `pub(crate) fn touch_resolver(state, ctx, action: &str, detail: Value)` | `structural_revision += 1`, `updated_at = ctx.now_ms`, append one entry (same as `touch`; resolver write-backs are structure changes for ordering) |
| `find` | `pub(crate) fn find<'a>(state: &'a mut RoomState, item_id: &str) -> Result<&'a mut PlaylistItem, PlaylistCmdError>` | Item by id, else `NotFound`. Shared with `player_writeback`. |
| `add_resolving` | `fn add_resolving(state, url_raw: &str, name: Option<&str>, ctx, dns: &dyn DnsLookup, allow: &AllowList) -> Result<String, PlaylistCmdError>` | Trims the URL (`BadPayload` when empty); enforces the cap (`Limit`); SSRF-gates with `assert_public_http_url_resolved_with_allowlist` (`Ssrf(reason)`); pushes a `remote_url` item with `ingestStatus: "resolving"`, empty `playableUrl`, name defaulting to the URL when blank, id `item-{structural_revision}` (the revision before this op's bump); logs `playlist.add` `{itemId, url}`. Returns the id. |
| `apply_resolved` | `fn apply_resolved(state, item_id, resolved: &ResolvedMedia, ctx) -> Result<(), PlaylistCmdError>` | Logs with `touch_resolver`. `NotFound` when the item is gone. Copies title, `playbackMode` (`direct`/`relay`), `source_kind = remote_url`, `playable_url`, sets `ready`, clears `ingestError`, writes extras `mediaStreams`, `textTracks`, `audioTracks`, `unavailableTextTracks`, `defaultStreamId`, `isLive`, sets chapters and sponsor segments, writes/removes `thumbnailUrl`, writes `durationSeconds` when known, writes/removes `author`. Logs `playlist.resolve` `{itemId, status: "ready"}`. |
| `apply_resolve_error` | `fn apply_resolve_error(state, item_id, message: &str, ctx) -> Result<(), PlaylistCmdError>` | Sets `ingestStatus: "error"`, `ingestError`, logs `playlist.resolve` `{status:"error", error}` with `touch_resolver`. |
| `reset_timeline` | `pub(super) fn reset_timeline(state, now_ms)` | Anchor 0, monotonic `server_now_ms`, clears `playback.sponsor`, clears `playback.pointers`. Does not touch `paused`. |
| `reorder` | `fn reorder(state, from: usize, to: usize, ctx) -> Result<(), PlaylistCmdError>` | `OutOfRange` for indices ≥ len. Removes and reinserts; when the head id changed, resets the timeline (the new head is current). Logs `playlist.reorder` `{from, to}`. |
| `remove` | `fn remove(state, item_id, ctx) -> Result<(), PlaylistCmdError>` | `NotFound`. Removing the head resets the timeline; any other removal leaves playback alone. Logs `playlist.remove` `{itemId}`. |
| `retry_reset` | `fn retry_reset(state, item_id, ctx) -> Result<(), PlaylistCmdError>` | Sets `resolving`, clears `ingestError` and `error`; logs `playlist.retry`. |

Note: `PLAYLIST_MESSAGE_TYPES` says "handled by T12"; the user-driven add,
add-local, reorder, remove, retry and import now run over REST
(`playlist::rest`). Only select/advance and the player write-backs remain on
the socket.

---

## playlist/advance.rs

The queue has no click-to-play. `playlist:advance {itemId, reason}` is the only
way the playing item changes besides removal.

| Item | Signature | Behaviour |
| --- | --- | --- |
| `ADVANCE_MESSAGE_TYPE` | `pub const &str = "playlist:advance"` | Wire type. |
| `ENDED_TOLERANCE_MS` | `pub const i64 = 1_500` | Drift allowance for an `ended` report. |
| `AdvanceOutcome` | `enum { Advanced { index: usize }, Noop }` | `Noop` leaves the state untouched (no bump, no log). |
| `advance` | `fn advance(state, item_id: &str, reason: AdvanceReason, ctx, can_mutate: bool) -> Result<AdvanceOutcome, PlaylistCmdError>` | Stale/duplicate `itemId` or a single-item playlist → `Noop` (checked before permission, so repeated `ended` reports never error). `Skip` needs `can_mutate`. `Ended`: with a known duration the server projection must have reached `duration - 1500 ms`, else `Unauthorized`; with an unknown duration it needs `can_mutate`. On success: remove the head, set `paused = false`, `reset_timeline`, log `playlist.advance` `{itemId, reason}`, return `Advanced {index: 0}`. |

The last item is never removed by advance.

---

## playlist/import.rs

`playlist:import {previewId, entryIds[]}` (owner/moderator; gated in the
router). The preview is loaded by id, the room id and caller id must both match
the record, then each entry is handled on its own. No resolver runs per entry
here; resolution stays lazy (first play), except the REST driver resolving the
queue head after the save.

Constants: `PREVIEW_NOT_FOUND_CODE` (`preview_not_found`),
`UNKNOWN_ENTRY_REASON` (`unknown_entry`), `DUPLICATE_REASON` (`duplicate`).

### Types

| Item | Shape | Notes |
| --- | --- | --- |
| `AddedItem` | `struct { entry_id, item_id }` | One added entry. |
| `EntryIssue` | `struct { entry_id, reason }` | One skipped/failed entry. |
| `ImportOutcome` | `struct { added: Vec<AddedItem>, skipped: Vec<EntryIssue>, failed: Vec<EntryIssue> }` (`Default`) | Per-entry results in request order. |

### Functions

| Item | Signature | Behaviour |
| --- | --- | --- |
| `parse_import_payload` | `fn parse_import_payload(preview_id: &str, entry_ids: Vec<String>) -> Option<(String, Vec<String>)>` | Non-empty trimmed preview id, no empty entry ids. |
| `parse_import_payload_value` | `fn parse_import_payload_value(payload: &Value) -> Option<(String, Vec<String>)>` | Decodes `{previewId, entryIds}` (camelCase, extra keys ignored) then the above. |
| `authorize_import` | `fn authorize_import(record, room_id, caller_id) -> Result<(), Value>` | Room and caller must match the record; `Err` is the `unauthorized` event, revealing nothing. |
| `preview_not_found_event` | `fn -> Value` | `room:error` `preview_not_found`. |
| `invalid_payload_event` | `fn -> Value` | `room:error` `invalid_payload`. |
| `outcome_view` | `fn outcome_view(&ImportOutcome) -> OutcomeView` | Wire view: entry/item ids and issue reasons only, no stored URL. |
| `import_entries` | `fn import_entries(state, record: &PreviewRecord, entry_ids, ctx, dns, allow) -> ImportOutcome` | Seeds the duplicate set with the canonical URLs of live items. Per entry: unknown id → `skipped`/`unknown_entry`; canonical duplicate of a live item or earlier entry → `skipped`/`duplicate`; no free slot → `skipped`/`playlist_limit`; preview `unavailable` → `failed` with that reason; otherwise `add_resolving` (SSRF still applies) and stamps `importedFromPlaylistId` and `isLive` on the item and on the `playlist.add` log detail. `Limit` → skipped, `Ssrf` → failed with the reason, other errors → failed with the code. |

---

## playlist/local.rs — local-file add and ready flip

Reached over REST (`POST /api/rooms/{id}/playlist/items/local`) with
`{localMediaId, name, mimeType, sizeBytes, durationSeconds?}`. The item stays
`resolving` until the provider publishes `local-media:ready`, which flips it
via `apply_local_ready` (called from `hub::local_media::mark_ready`).

Constants: `MAX_NAME_CHARS` 256, `MAX_MIME_CHARS` 128, `MAX_SIZE_BYTES`
`1 << 40` (1 TiB), `MAX_DURATION_SECS` 24 h.

### Types

| Item | Shape | Notes |
| --- | --- | --- |
| `ParsedAddLocal` | `struct { local_media_id, name, mime_type, size_bytes, duration_secs: Option<f64> }` | Validated payload. |
| `AddLocalParams` | `struct { local_media_id, name, mime_type, size_bytes, duration_seconds: Option<f64> }` | Transport-neutral input (socket or REST body). |

### Functions

| Item | Signature | Behaviour |
| --- | --- | --- |
| `is_uuid` | `fn is_uuid(&str) -> bool` | Strict `8-4-4-4-12` hex, any version, length 36. |
| `is_format_char` (private) | `fn is_format_char(c: char) -> bool` | `Cf` ranges stripped alongside control chars: soft hyphen, bidi controls, zero-width, tags/variation-selector supplement, etc. |
| `sanitize_media_title` | `fn sanitize_media_title(&str) -> Option<String>` | Port of `sanitizeMediaTitle`: reject `javascript:`/`data:` prefixes after trim+lowercase; strip controls, format chars and `< > " ' \``; collapse whitespace; reject empty; cap 256 chars; trim trailing whitespace. No NFC normalization. |
| `parse_add_local` | `fn parse_add_local(&AddLocalParams) -> Result<ParsedAddLocal, PlaylistCmdError>` | Any violation → `BadPayload`: non-uuid id, unusable name, empty/oversized mime, size outside `1..=1 TiB`, non-finite/non-positive/>24 h duration. |
| `add_local` | `fn add_local(state, parsed, caller_id: &str, ctx) -> Result<String, PlaylistCmdError>` | Cap check (`Limit`); pushes a `local_file` item with `playbackMode: relay`, `resolving`, extras `localMediaId`, `localOriginUserId` (when the caller id is non-empty), `localMimeType`, `localSizeBytes`, `durationSeconds?`; bumps revision; logs `playlist.add` `{itemId, localMediaId}`. |
| `apply_local_ready` | `fn apply_local_ready(state, local_media_id: &str, ctx) -> bool` | Finds the first `local_file` item for the id still `resolving`; flips to `ready`, sets `playable_url = /api/media/local/{id}`; bumps revision; logs `playlist.resolve` `{itemId, status:"ready", localMediaId}`. `false` when nothing matched. |

---

## playlist/player_writeback.rs

Three socket write-backs for the current item; each logs one action entry.

| Item | Signature | Behaviour |
| --- | --- | --- |
| `item_error` | `fn item_error(state, item_id, message: &str, ctx) -> Result<(), PlaylistCmdError>` | Sets `ingestStatus: "error"` and `ingestError`. Logs `playlist.item_error` `{itemId, error}` with `touch_resolver`. |
| `item_duration` | `fn item_duration(state, item_id, secs: f64, ctx) -> Result<(), PlaylistCmdError>` | Rejects non-finite/negative (`BadPayload`); sets the durable `durationSeconds`; logs `playlist.item_duration` (a durable write, with the structural bump). This is also the write path for the background duration probe (`resolve::duration`). |
| `item_title` | `fn item_title(state, item_id, title: &str, ctx) -> Result<(), PlaylistCmdError>` | Sets `name`; logs `playlist.item_title`. |

---

## Playlist item ingest state machine

Applies to `remote_url` and `local_file` items (`ingest_status` and the other resolver fields, stored per item in Valkey).

```mermaid
stateDiagram-v2
  [*] --> Resolving: add_resolving or add_local
  Resolving --> Ready: apply_resolved (remote) / apply_local_ready (local provider)
  Resolving --> Error: apply_resolve_error (resolver or mint failure)
  Error --> Resolving: retry_reset then resolver re-run
  Ready --> [*]: remove
  Error --> [*]: remove
```

Notes:
- `apply_resolved` and `apply_resolve_error` do not check the current status;
  they are called for the item state they expect (first play, reclaim, stale
  refresh for `apply_resolved`; first play, reclaim, REST retry for
  `apply_resolve_error`).
- The player `playlist:item:error` write-back sets `ingest_status` to `error`
  and `ingest_error` to the reported message, like the resolver's own failure.
- Local items never run the resolver; their `ready` transition comes from the
  provider's `local-media:ready`.
- Imported items are `resolving` with a source URL; the first play
  (`playlist:advance`) triggers the lazy resolve (`resolve::first_play`).

## Queue head semantics

- The playlist head (`playlist[0]`) is the playing item; the projection, seek
  clamp, SponsorBlock segments and duration checks all read it.
- `reorder` and `remove` reset the timeline only when the head id changes.
- `advance` removes the head, unpauses, and resets the timeline; the last item
  is never advanced away.
- `playlist:select` is rejected (`selection_locked`); the only playing-item
  switch is `advance`.
