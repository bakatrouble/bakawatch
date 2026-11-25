# Client → server: local-file relay, ABR, viewer token, WebRTC signaling

Sources: `crates/schema/src/ws/client/{media,signal}.rs`,
`crates/ws/src/inbound/local_media.rs`, `crates/ws/src/signal.rs`,
`crates/realtime/src/hub/{local_media,abr}.rs`,
`crates/realtime/src/playlist/local.rs`,
`crates/media/src/local/{relay,hls,viewer,serve}.rs`,
`crates/store/src/media.rs`,
`web/src/composables/{useLocalShare,useLocalAbr}.ts`.

Five message types for provider-held local files and P2P signaling. None of
them has a buffering wait, ticker, or snapshot beyond the one the relay flip
produces.

| Type | Gate | Bucket | Direct reply |
| --- | --- | --- | --- |
| `local-media:chunk` | mutate | none | none (only `invalid_payload`/`unauthorized`) |
| `local-media:ready` | mutate | none | none |
| `local-media:abr:publish` | mutate | none | S2C `local-media:ready` |
| `viewer:remint` | none | none | `session:capabilities` |
| `local-media:webrtc:signal` | none | `webrtc_signal` | none (only errors) |

All five are intercepted by `dispatch_direct`
(`crates/ws/src/inbound/mod.rs`) before the router; each handler that mutates
runs `gate::authorize(sock.session_kind, sock.role, <type>)` itself.

## `local-media:chunk`

The provider's answer to a parked `local-media:read`. Two forms on the same
wire type.

### Wire shape — JSON form

| Field | Type | Meaning |
| --- | --- | --- |
| `type` | `"local-media:chunk"` | discriminator |
| `requestId` | string | **required** by the struct; addresses the parked read and doubles as the dedupe id |
| `sourceUserId` | string? | sender identity, unused by the handler |
| `localMediaId` | string? | media the bytes belong to (data form only) |
| `data` | string? | base64 bytes (data form) |
| `error` | string? | provider failure message; completes the read with an error |

`local-media:chunk` is the one client message that does not flatten `Envelope`
and carries no `roomId`; `room_slug()` returns `None` for it.

### Wire shape — binary form

`u32 BE id-len || requestId (UTF-8) || raw block bytes`
(`encode_chunk_frame` / `parse_chunk_frame`,
`crates/media/src/local/relay.rs`). Binary carries bytes only; errors use the
JSON form. A malformed binary frame is dropped with no reply and does not close
the socket.

### Gate, limits, validation

- Gate: mutate (both the JSON and the binary handler).
- Bucket: none. The per-socket `requestId` dedupe applies to text frames only,
  so a repeated binary answer is not deduped; a duplicate `requestId` simply
  finds no parked read and is dropped.
- JSON parse (`parse_chunk_payload`): a blank `requestId` →
  `invalid_payload`; an `error` field completes the read as a provider error
  without needing media id or data; otherwise a non-blank `localMediaId` and a
  base64 `data` are required, and bad base64 → `invalid_payload`.
- Binary parse: short frame, overlong id length, bad UTF-8, or a blank id →
  the frame is dropped (`ChunkParseError`), no reply.

### Handler chain

```mermaid
sequenceDiagram
    participant P as Provider
    participant T as "ws::transport::frame"
    participant H as "inbound::local_media"
    participant M as "media::local::relay PendingChunks"
    participant R as "HTTP range route (earlier)"
    R->>R: pending.begin() -> requestId
    R->>P: fanout local-media:read {requestId, targetUserId, start, end}
    P->>T: local-media:chunk (binary or JSON)
    T->>H: handle_binary_chunk / handle_local_chunk
    H->>H: gate::authorize
    H->>M: accept_chunk_frame / accept_chunk_json -> complete(requestId)
    M-->>R: oneshot resolves with bytes or a provider error
    Note over P: no reply on success or on a late/unknown requestId
```

1. The read itself is created by the HTTP range route
   (`crates/media/src/local/serve.rs::read_block_from_provider`): it parks a
   `oneshot` sender under a fresh `requestId` in `PendingChunks` and publishes
   S2C `local-media:read` on the room fan-out.
2. The provider's chunk completes the parked read. `PendingChunks::complete`
   returns `false` for a late or unknown id (the request timed out or was
   already answered): the chunk is dropped silently.
3. The range route writes the block to the block cache and serves it; a
   provider error maps to a 502-class refusal, a timeout to 504.

### Store and side effects

No room-state write. The range route caches the delivered block
(`store.media.block_put`) and later reads come from the cache.

### Web reaction

`useLocalShare` handles S2C `local-media:read`: it slices
`[start, end]` from the in-memory `File`, clamps the range, and answers with
the binary frame first (`socket.sendBinary(encodeChunkFrame(...))`), falling
back to JSON base64. Failures answer JSON
`{type: "local-media:chunk", requestId, error}` with
`provider_unavailable`, `invalid_range`, or `read_failed`.

## `local-media:ready`

### Wire shape

| Field | Type | Meaning |
| --- | --- | --- |
| `type` | `"local-media:ready"` | discriminator |
| `requestId`, `roomId`, `sourceUserId` | strings | envelope |
| `localMediaId` | string | the provider's id |
| `name` | string? | display name |
| `sizeBytes` | number? | file size |
| `contentType` | string? | MIME type |
| `ready` | bool? | defaults to `true`; `false` unmarks the socket |

The S2C ABR reply uses the same wire name with a different struct; see
[09-server-media.md](09-server-media.md).

### Gate and validation

- Gate: mutate.
- `localMediaId` trimmed; empty → `invalid_payload`.
- Room = envelope slug or joined room, and the sender needs a `user_id`; either
  missing → `invalid_payload`.
- No bucket.

### Handler chain

`handle_local_ready` (`crates/ws/src/inbound/local_media.rs`):

- `ready: false` → `local_media::mark_unready` → `ProviderTable::mark_unready`
  (removes the socket from the media's provider set). No reply, no store write.
  Viewer capabilities stay valid; the range route answers 410 while no provider
  socket is online.
- `ready: true|absent` → `local_media::mark_ready`:
  1. `store.media.meta_put(LocalMediaMeta {id, roomId, ownerUserId, name,
     sizeBytes, contentType, ready: true, abr: None})`; failure →
     `room:error internal`.
  2. `store.media.owner_add(room, owner, mediaId)` (owner set); failure →
     `internal`.
  3. `hub.providers().mark_ready(room, media, owner, socket)` (in-process
     provider presence).
  4. `backend.update_room(room, |state| playlist::local::apply_local_ready(
     state, mediaId, ctx))` — flips a `resolving` local playlist item with this
     `localMediaId` to `ready`, stamps `playableUrl` to
     `/api/media/local/{id}`, bumps the revision, and logs
     `playlist.resolve` with `{itemId, status: "ready", localMediaId}`. If no
     item matches, the closure returns `Err(())` so the CAS loop makes no write.
  5. When the item flipped: `room:snapshot` published to the room.

### Resulting messages

| Message | Recipients | When |
| --- | --- | --- |
| `room:snapshot` | room | a waiting playlist item flipped |
| `room:error internal` | sender | meta/owner write failed |
| `room:error unauthorized` / `invalid_payload` | sender | gate / empty id / no room or identity |
| (none) | — | `ready: false`, or no matching item |

### Web reaction

`useLocalShare.shareFile` (single file) and `useLocalAbr.shareVariantFile`
(each variant) call `POST /api/rooms/{id}/playlist/items/local` **first**, then
send `local-media:ready {localMediaId, ready: true, name, sizeBytes,
contentType}` so the server flips the item from `resolving`. Neither composable
subscribes to the S2C `local-media:ready` reply.

## `local-media:abr:publish`

### Wire shape

| Field | Type | Meaning |
| --- | --- | --- |
| `type` | `"local-media:abr:publish"` | discriminator |
| `requestId`, `roomId`, `sourceUserId` | strings | envelope |
| `parentLocalMediaId` | string | parent file's id |
| `durationSec` | number | parent duration in seconds |
| `variants` | array of `AbrVariant` | 1–8 renditions |

`AbrVariant` (`crates/schema/src/shared/media.rs`): `localMediaId` (string),
`height` (u32), `bandwidth` (u64 bits/s), `label` (string, default `""`),
`mimeType` (string?), `sizeBytes` (u64?), `name` (string, default `""`).

### Gate and validation

Gate: mutate. Room = envelope slug or joined room plus the sender's `user_id`;
missing either → `invalid_payload`. No bucket.

`parse_abr_publish` (`crates/media/src/local/hls.rs`):

| Rule | Bound |
| --- | --- |
| parent id | trimmed, non-empty, ≤ 128 chars |
| `durationSec` | finite, `> 0`, ≤ `MAX_DURATION_SECS` (7 days) |
| variants | 1–`MAX_VARIANTS` (8) |
| variant id | trimmed, non-empty, ≤ 128 chars, unique |
| height | 1–`MAX_HEIGHT_PX` (4320), unique across variants |
| bandwidth | 1–`MAX_BANDWIDTH_BPS` (200 000 000) |
| label | ≤ 64 chars |
| `sizeBytes` | when present, 1–`MAX_VARIANT_BYTES` (1 << 43) |

Any violation → `invalid_payload`.

### Handler chain

```mermaid
sequenceDiagram
    participant C as Provider
    participant H as "inbound::local_media::handle_abr_publish"
    participant A as "hub::abr::publish"
    participant M as "store.media"
    participant B as "RoomBackend"
    participant F as "Fanout"
    C->>H: local-media:abr:publish
    H->>H: gate + room_and_owner
    H->>A: publish(room, owner, parent, duration, variants)
    A->>A: parse_abr_publish
    A->>M: meta_get(parent)
    A->>A: room match + ownership check
    A->>M: apply_abr_to_meta + meta_put
    A->>B: update_room (revision bump + restamp playableUrl)
    A->>F: room:snapshot to room
    A-->>C: local-media:ready {roomId, localMediaId, ready:true}
```

1. `store.media.meta_get(parent)`: a stored record from another room →
   `invalid_payload`.
2. Ownership: `meta.ownerUserId == sender` **or**
   `ProviderTable::owner_of(room, parent) == sender`; otherwise
   `unauthorized`.
3. `apply_abr_to_meta` stores the rendition set on the `abr` field and
   `meta_put` persists it (no TTL).
4. `backend.update_room`: bump `structuralRevision`, stamp `updatedAt`, and
   restamp every matching `local_file` playlist item's `playableUrl` to
   `/api/media/local/{parent}/hls`.
5. Fan out `room:snapshot`; answer the sender directly with the flat
   `local-media:ready {roomId, localMediaId, ready: true}`.

### Store and errors

`store.media.meta_get`, `store.media.meta_put`, one CAS update.
Errors: `invalid_payload` (parse, room mismatch), `unauthorized` (gate or
ownership), `room_not_found` (room gone at update), `internal` (store).

### Web reaction

`useLocalAbr.pickAndShareAbr`: shares up to 8 files (each via REST add-local +
`local-media:ready`), requires distinct heights and a probeable parent
duration, estimates bandwidth from size and duration, labels by height, then
sends one `local-media:abr:publish` with the parent first. No subscription to
the reply.

## `viewer:remint`

### Wire shape

| Field | Type |
| --- | --- |
| `type` | `"viewer:remint"` |
| `requestId`, `roomId`, `sourceUserId` | envelope only |

### Gate and handler

No gate (not in `op_class_for`), no bucket. `handle_viewer_remint` →
`hub::local_media::viewer_remint(hub, room, user, role)`:

- room or `user_id` missing → `room:error` / `invalid_payload`;
- `issue_viewer_capability(store, room, user)` mints a token, stores
  `ViewerCapability {tokenHash, userId, roomId, boundIp: ""}` with
  `VIEWER_CAPABILITY_TTL_SECS`, and returns the raw token;
- success → direct `session:capabilities {roomId, payload: {roomId, userId,
  role, canMutate, viewerToken}}` on the sender's socket;
- store failure → `room:error internal`.

Store: one viewer-capability write. No fan-out.

### Web reaction

No sender in `web/src`. The web client only consumes `session:capabilities`
(join mint) and refreshes its stored `viewerToken` when one arrives.

## `local-media:webrtc:signal`

### Wire shape

| Field | Type | Meaning |
| --- | --- | --- |
| `type` | `"local-media:webrtc:signal"` | discriminator |
| `requestId`, `roomId`, `sourceUserId` | strings | envelope |
| `localMediaId` | string | media the P2P session bootstraps |
| `targetUserId` | string | receiving participant, must be in the same room |
| `signal` | `SignalBody` | see below |

`SignalBody`: `type` = `"offer"` \| `"answer"` \| `"ice"` \| `"hangup"`;
`sdp` (string?), `candidate` (string?), `sdpMid` (string?),
`sdpMLineIndex` (i64?, wire name keeps the `MLine` capitalization).

### Gate and validation

- No gate: signaling is deliberately open to every role, guests included, so a
  viewer can offer/answer the provider. The target must be a participant.
- Bucket `webrtc_signal`: 60 cells, one message costs 4 cells (the client
  batches up to 4), replenishment 1 per 20 s/60.
- `parse_signal_message` (`crates/ws/src/signal.rs`): `localMediaId`
  trimmed non-empty ≤ 128; `targetUserId` trimmed non-empty ≤ 128; `sdp` ≤
  256 KiB; `candidate` ≤ 8 KiB; `sdpMid` ≤ 64 chars; `sdpMLineIndex` in
  `0..=64`. Any violation → `invalid_payload`.

### Handler chain

```mermaid
sequenceDiagram
    participant A as Sender
    participant R as "Router bucket"
    participant H as "ws::signal::handle_webrtc_signal"
    participant B as "RoomBackend"
    participant F as "Fanout"
    participant T as Target
    A->>R: local-media:webrtc:signal
    R->>H: RouteOutcome::Signal
    H->>H: parse bounds
    H->>H: room = envelope slug or joined room, sender id
    H->>B: load_room(room) -> participants
    H->>F: room_target(room, targetUserId, signal_event)
    F->>T: local-media:webrtc:signal {roomId, localMediaId, fromUserId, signal}
    Note over T: only the target user's sockets receive it
```

- `target_in_room` reads the room through `backend.load_room` and checks
  `participants.contains_key(target)`; an unknown room counts as "not in room"
  → `target_not_in_room`.
- The S2C echo is rebuilt from the validated fields with the sender as
  `fromUserId`; unknown client fields are stripped.
- Nothing is stored (signals are ephemeral; no Valkey key).

Errors: `invalid_payload` (bounds, missing room/identity), `target_not_in_room`,
`rate_limited`. Accepted signals are fire-and-forget: the sender gets no ack.

### Web reaction

`local-media:webrtc:signal` is listed in `KNOWN_SERVER_TYPES` and bridged by
`RoomSocket`, but no composable subscribes to it and no code sends it: the web
player does not implement the P2P path (local files are served over the HTTP
range route instead).
