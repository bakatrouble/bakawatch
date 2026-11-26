# Server → client: media and preview frames

Sources: `crates/schema/src/ws/server/media.rs`,
`crates/schema/src/shared/playlist/import.rs`,
`crates/realtime/src/playlist/preview.rs`,
`crates/realtime/src/hub/{preview,abr}.rs`,
`crates/media/src/local/{relay,hls,serve}.rs`,
`crates/api/src/routes/local_range.rs`,
`crates/ws/src/signal.rs`,
`web/src/composables/{usePlaylist,useLocalShare}.ts`.

Four frames. Three are fully flat (no nested `payload`); one carries the preview
entry list.

## `playlist:preview:result`

### Wire shape

```
{ type: "playlist:preview:result", previewId, truncated, totalCount,
  entries: [ {entryId, index, title, durationSeconds?, isLive, duplicate,
              unavailable?, thumbnailUrl?} ] }
```

| Field | Type | Meaning |
| --- | --- | --- |
| `previewId` | string | pass back to `POST /api/rooms/{id}/playlist/import` |
| `truncated` | bool | enumeration was cut at the import cap |
| `totalCount` | usize | entries the source listed before the cap |
| `entries[].entryId` | string | stable within the preview: `entry-{index}` |
| `entries[].index` | usize | 0-based position |
| `entries[].title` | string | entry title |
| `entries[].durationSeconds` | number? | when reported |
| `entries[].isLive` | bool | always `false` at preview time |
| `entries[].duplicate` | bool | same canonical URL already queued or repeated in the preview |
| `entries[].unavailable` | string? | extractor's unavailability reason |
| `entries[].thumbnailUrl` | string? | minted proxy URL (Jellyfin) |

The stored entry URLs never ride the wire.

### Emitter

`playlist::preview::preview_result_event(&record)`, called by
`hub::preview::run_preview` after `save_preview` succeeded. Direct reply on the
sender's socket only (the requester is bound to the record by `caller_id` and
`room_id`). Nothing is fanned out.

If the preview fails, the sender gets `room:error` instead (codes in
[04-client-playlist.md](04-client-playlist.md)).

### Client reaction

`usePlaylist.onPreviewResult` → `parsePlaylistPreview`: stores
`{previewId, entries, truncated, totalCount}`, clears `previewPending`, resets
import state. The import dialog renders the entries with duplicate/unavailable
badges; `confirmImport` sends the chosen `entryIds` over REST. The import answer
is the REST response; new rows arrive by the fanned-out `room:snapshot`.

## `local-media:read`

### Wire shape

Fully flat:

```
{ type: "local-media:read", roomId, requestId, targetUserId,
  localMediaId, start, end }
```

`requestId` is the parked read's id and also the dedupe key; `targetUserId` is
the owner the request is addressed to; `start`/`end` are inclusive byte offsets.

### Emitter

`crates/media/src/local/serve.rs::read_block_from_provider`:

1. A block miss in the range route (`GET /api/media/local/{id}` with a viewer
   capability) parks a oneshot in `hub.pending_chunks()`; `begin()` returns a
   32-hex-char `requestId`.
2. It sends `FanoutEvent::room_target(room, owner, local_media_read_event_for(...))`
   through the hub's fan-out sender (`RangeService { events: hub.fanout().sender(), … }`,
   wired in `crates/api/src/routes/local_range.rs`). `FanoutEvent::delivers_to`
   passes it only to sockets of the owner; other members never receive it.
3. It waits `provider_timeout` for the chunk; on timeout it cancels the parked
   read and the HTTP route answers 504.

The alternate builder `local_media_read_event` (with `targetUserId: ""`) is used
by unit tests only.

Chunk acceptance (`hub::local_media::accept_chunk_json` / `accept_chunk_frame`)
completes a parked read only when the answering socket serves that read's media
(`ProviderTable::serves`). The check uses the media recorded when the read was
parked (`PendingChunks::target`), so a claimed `localMediaId` cannot redirect a
chunk. Other sockets' chunks are dropped without a reply.

`local-media:ready` (`hub::local_media::mark_ready`) refuses with
`unauthorized` when the stored record for the media id belongs to another
user, so a guest cannot register as the provider of the owner's file.

```mermaid
sequenceDiagram
    participant V as Viewer
    participant R as "HTTP range route"
    participant P as "PendingChunks"
    participant F as Fanout
    participant O as "provider browser (owner)"
    V->>R: GET range (vt, uid)
    R->>P: begin(room, media) -> requestId
    R->>F: local-media:read {requestId, targetUserId = owner, start, end}
    F->>O: frame (owner's sockets only)
    O->>O: slice the in-memory File
    O-->>R: local-media:chunk (binary or JSON), accepted from a serving socket
    R-->>V: bytes (and caches the block)
```

### Client reaction

`useLocalShare.answerRead` ignores a frame unless its `targetUserId` equals the
local uid (`getSelfUid`, passed from `Room.vue`). It then reads
`requestId`/`localMediaId`/`start`/`end` and looks the media up in the local
file registry; a missing file answers the JSON error
`provider_unavailable`, a bad range `invalid_range`, a read failure
`read_failed`. Successful bytes go out as the binary chunk frame, with the JSON
base64 form as fallback. Only the sharing tab holds the file registered, and the
server now addresses reads to it alone.

## `local-media:ready` (ABR reply)

### Wire shape

Fully flat:

```
{ type: "local-media:ready", roomId, localMediaId, ready: true }
```

Same wire name as the C2S provider announcement, different struct
(`LocalMediaReadyReplyMessage`).

### Emitter

`crates/media/src/local/hls.rs::abr_ready_event(room, parent_id)`, returned by
`hub::abr::publish` as a direct reply to the `local-media:abr:publish` sender,
after the rendition record is stored and the snapshot is fanned out. The room
learns about the renditions through `room:snapshot`, not through this frame.

### Client reaction

None: the web client subscribes to `local-media:read` only. The reply is
diagnostic; `useLocalAbr` does not wait for it.

## `local-media:webrtc:signal` (forwarded signal)

### Wire shape

Fully flat:

```
{ type: "local-media:webrtc:signal", roomId, localMediaId, fromUserId,
  signal: {type: "offer"|"answer"|"ice"|"hangup",
           sdp?, candidate?, sdpMid?, sdpMLineIndex?} }
```

Built by `ws::signal::signal_event` from the validated C2S fields:
`fromUserId` is the sender, unknown client fields are stripped.

### Emitter and delivery

`ws::signal::handle_webrtc_signal` publishes
`FanoutEvent::room_target(room, targetUserId, signal_event(...))`. Only the
target user's sockets in that room receive it (`delivers_to` compares the
event's `target_user_id` with the socket's `user_id`). Nothing is persisted and
the frame never reaches the room at large.

### Client reaction

No consumer in the web client: the type is in `KNOWN_SERVER_TYPES` (so it is
bridged and typed) but no composable subscribes, and nothing sends the C2S
counterpart.
