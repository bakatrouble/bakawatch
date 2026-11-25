# Shared playback, playlist and media payloads

Files: `crates/schema/src/shared/playback/mod.rs`,
`shared/playback/command.rs`, `shared/playlist/mod.rs`,
`shared/playlist/command.rs`, `shared/playlist/import.rs`,
`shared/media.rs`.

## `PlaybackMode` (`shared/playback/mod.rs`)

`#[serde(rename_all = "lowercase")]`: `direct` (browser fetches source URLs
itself) or `relay` (browser must go through the server relay). Serialize only.
Used by `CheckSuccess.playbackMode` and playlist item `playbackMode`.

## Playback commands (`shared/playback/command.rs`)

### Constants

| Constant | Value | Meaning |
| --- | --- | --- |
| `MAX_POSITION_MS` | `86_400_000.0` | One day; larger positions are rejected |
| `MIN_PLAYBACK_RATE` | `0.25` | Lower bound, rejected not clamped |
| `MAX_PLAYBACK_RATE` | `3.0` | Upper bound |

### `PlaybackOp`

`Play`, `Pause`, `Seek`, `Rate`, `LoopVideo`, `SponsorCancel`, `SponsorUndo`;
`ALL` has the seven in that order. `message_type(self)` returns the wire name;
`from_message_type(&str) -> Option<Self>` parses it.

| Op | Wire type |
| --- | --- |
| `Play` | `playback:play` |
| `Pause` | `playback:pause` |
| `Seek` | `playback:seek` |
| `Rate` | `playback:rate` |
| `LoopVideo` | `playback:loop:video` |
| `SponsorCancel` | `sponsorblock:cancel` |
| `SponsorUndo` | `sponsorblock:undo` |

### `PlaybackError`

One variant: `InvalidPayload`. Guests are nacked before the handler runs, so
this is the only failure a handler reports.

### Message structs

All are camelCase, carry `type` (default `""`) and the flattened `Envelope`.

| Struct | `type` | Fields |
| --- | --- | --- |
| `PlaybackPlayMessage` | `playback:play` | `currentTimeMs?: f64` (advisory, `0..=86400000`) |
| `PlaybackPauseMessage` | `playback:pause` | `currentTimeMs?: f64` (advisory, same range) |
| `PlaybackSeekMessage` | `playback:seek` | `targetMs: f64` (required, `0..=86400000`, later clamped to the item duration); `inProgress?: bool` (lenient; `true` marks a scrub report that moves the position but writes no action-log entry) |
| `PlaybackRateMessage` | `playback:rate` | `playbackRate: f64` (`0.25..=3.0`) |
| `PlaybackLoopVideoMessage` | `playback:loop:video` | `mode: LoopMode` (`off`/`once`/`always`) |
| `SponsorCancelMessage` | `sponsorblock:cancel` | envelope only |
| `SponsorUndoMessage` | `sponsorblock:undo` | envelope only |

### `PlaybackCommand`

Enum wrapping the seven structs; `op()` returns the `PlaybackOp`.

### Validation

| Function | Rule |
| --- | --- |
| `check_current_time_ms(Option<f64>)` | Rejects non-finite, `< 0`, `> MAX_POSITION_MS` |
| `check_target_ms(f64)` | Same range check |
| `check_rate(f64)` | Rejects non-finite, `< 0.25`, `> 3.0` |
| `check_command(&PlaybackCommand)` | Applies the above per variant; loop and sponsor commands have no numeric checks |
| `decode_command(msg_type, envelope: &Value)` | Parses the op, deserialises the matching struct (any error → `InvalidPayload`), then runs `check_command` |

`Err` from any of these means nack `invalid_payload`. The transport-level
`command_from_message(&ClientMessage)` lives in `bakawatch-ws`; this crate has
the typed converter in `ws/client/mod.rs` (see
[01-ws-envelope-client.md](01-ws-envelope-client.md)).

## Playlist commands (`shared/playlist/command.rs`)

### `AdvanceReason`

`#[serde(rename_all = "lowercase")]`: `skip` (the skip button, mutators only)
or `ended` (a viewer's end-of-media report, any joined member, deduped by id).
`as_str()` returns the wire spelling for the action log and the advance gate.

### Message structs

| Struct | `type` | Fields |
| --- | --- | --- |
| `PlaylistSelectMessage` | `playlist:select` | `index: u64` (default `0`). The op is rejected with `selection_locked` without reading the position |
| `PlaylistAdvanceMessage` | `playlist:advance` | `itemId: String` (expected current item), `reason: AdvanceReason` |
| `PlaylistItemErrorMessage` | `playlist:item:error` | `itemId: String`, `error: String` |
| `PlaylistItemDurationMessage` | `playlist:item:duration` | `itemId: String`, plus three optional duration aliases: `durationSeconds?: f64` (preferred), `durationMs?: f64`, `duration?: f64` (seconds) |
| `PlaylistItemTitleMessage` | `playlist:item:title` | `itemId: String`, `title: String` |

`PlaylistSelectMessage` is rejected on purpose: the playlist is a queue and row
clicks must never switch the playing item; use `playlist:advance`.

`PlaylistAdvanceMessage` applies only when `itemId` is the current item's id
(duplicates and stale reports are no-ops); the last item is never removed.

### `PlaylistCommand`

`Select`, `Advance`, `ItemError`, `ItemDuration`, `ItemTitle`.
`decode_playlist_command(msg_type, envelope)` parses the matching struct or
returns the serde decode error (mapped to `invalid_payload` by the caller).
Range checks stay on the typed structs at the call site.

## Preview and import views (`shared/playlist/import.rs`)

### `PreviewEntryView`

| Field | JSON | Notes |
| --- | --- | --- |
| `entry_id` | `entryId` | Stable within the preview: `entry-{index}` |
| `index` | `index` | 0-based position in the (possibly truncated) preview |
| `title` | `title` | |
| `duration_seconds` | `durationSeconds` | Optional, omitted when unknown |
| `is_live` | `isLive` | Always `false`: flat entries carry no live flag |
| `duplicate` | `duplicate` | Already in the room playlist or repeated inside the preview |
| `unavailable` | `unavailable` | Optional reason; absent when importable |
| `thumbnail_url` | `thumbnailUrl` | Optional minted proxy URL of the thumbnail |

### `PreviewResultMessage` — `playlist:preview:result`

`{ type, previewId, truncated, totalCount, entries }`. `truncated` marks a cut
at the import cap; `totalCount` is the number of entries the source listed
before the cut. Answers the sender's socket only. `TYPE` and
`new(preview_id, truncated, total_count, entries)`.

### `AddedItemView` and `EntryIssueView`

`AddedItemView { entryId, itemId }` — one imported entry.

`EntryIssueView { entryId, reason }` — `reason` documented as
`unknown_entry`, `duplicate`, `playlist_limit`, or a failure reason.

### `ImportOutcome`

`{ added: Vec<AddedItemView>, skipped: Vec<EntryIssueView>, failed:
Vec<EntryIssueView> }`, plus `new(added, skipped, failed)`. Used as
`ImportResponse.outcome` on the REST import route.

## `AbrVariant` (`shared/media.rs`)

One ABR rendition as published by the provider browser.

| Field | JSON | Notes |
| --- | --- | --- |
| `local_media_id` | `localMediaId` | The rendition file's own `media:local:{id}` |
| `height` | `height` | Pixels; width is estimated 16:9 |
| `bandwidth` | `bandwidth` | Bit/s, `1..=MAX_BANDWIDTH_BPS` |
| `label` | `label` | Display label (≤64 chars), `#[serde(default)]` |
| `mime_type` | `mimeType` | Optional, omitted when `None` |
| `size_bytes` | `sizeBytes` | Optional, `1..=MAX_VARIANT_BYTES` |
| `name` | `name` | Display name, `#[serde(default)]` |

Numeric bounds declared here: `MAX_BANDWIDTH_BPS = 200_000_000`,
`MAX_VARIANT_BYTES = 1 << 43`. The bound checks themselves are in the
`local-media:abr:publish` handler.
