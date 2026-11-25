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
2. It sends `FanoutEvent::room(room, local_media_read_event_for(...))` through
   the hub's fan-out sender (`RangeService { events: hub.fanout().sender(), … }`,
   wired in `crates/api/src/routes/local_range.rs`).
3. It waits `provider_timeout` for the chunk; on timeout it cancels the parked
   read and the HTTP route answers 504.

The event is published with `FanoutEvent::room`, **not** `room_target`: every
socket joined to the room receives the frame, and the `targetUserId` field is
what tells the provider's browser that the read is for it. Other members are
expected to ignore it. (The `FanoutEvent::delivers_to` filter has no target to
apply here, so `targetUserId` is not enforced server-side for this frame.)

The alternate builder `local_media_read_event` (with `targetUserId: ""`) is used
by unit tests only.

```mermaid
sequenceDiagram
    participant V as Viewer
    participant R as "HTTP range route"
    participant P as "PendingChunks"
    participant F as Fanout
    participant O as "provider browser"
    V->>R: GET range (vt, uid)
    R->>P: begin() -> requestId
    R->>F: local-media:read {requestId, targetUserId, start, end}
    F->>O: frame (all room members receive it)
    O->>O: slice the in-memory File
    O-->>R: local-media:chunk (binary or JSON)
    R-->>V: bytes (and caches the block)
```

### Client reaction

`useLocalShare.answerRead`: checks `targetUserId`? — it reads
`requestId`/`localMediaId`/`start`/`end` and looks the media up in the local
file registry; a missing file answers the JSON error
`provider_unavailable`, a bad range `invalid_range`, a read failure
`read_failed`. Successful bytes go out as the binary chunk frame, with the JSON
base64 form as fallback. Every room page runs this subscription, so any member
holding the same `localMediaId` could answer; in practice only the sharing tab
has the file registered.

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
