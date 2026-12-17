# Client → server: presence, seek preview, pointer, viewer preferences

Sources: `crates/schema/src/shared/room/presence.rs`,
`crates/ws/src/inbound/{presence_media,cursor_point}.rs`,
`crates/schema/src/room/rules/presence/{mod,cursor}.rs`,
`crates/realtime/src/dispatch/{mod,s2c}.rs`,
`crates/realtime/src/hub/{ticker,departure}.rs`,
`crates/schema/src/room/rules/gate.rs`, `crates/ratelimit/src/room.rs`,
`web/app/composables/{usePresenceReporter,useRoomPlayback,useViewerMediaPreferences,useCursorPointer}.ts`,
`web/app/stores/{room,room-presence,room-pointers,room-seek-preview}.ts`.

Four message types. Three of them change room state visibly; the fourth stores
a private per-viewer choice.

| Type | Gate | Bucket | Fans out |
| --- | --- | --- | --- |
| `participant:update` | none | `participant_update` | `presence:batch` to the room |
| `seek:preview` | mutate | `seek_preview` | `room:control` to the room |
| `cursor:point` | none | `cursor_point` | `room:control` to the room |
| `viewer:media:preferences` | mutate | none | nothing |

```mermaid
sequenceDiagram
    participant C as Client
    participant R as Router
    participant H as "inbound presence handlers"
    participant B as "RoomBackend update_room"
    participant F as Fanout
    C->>R: participant:update / seek:preview / cursor:point / viewer:media:preferences
    R->>R: bucket (presence, seek, cursor) then gate (seek, preferences)
    R->>H: typed handler
    H->>B: CAS update (presence fields / seekPreview / pointers / preferences)
    alt participant:update
        H->>F: presence:batch to room
    else seek:preview or cursor:point
        H->>F: room:control playback shape to room
    else viewer:media:preferences
        Note over H: private, no fan-out
    end
```

## `participant:update`

### Wire shape

| Field | Type | Meaning |
| --- | --- | --- |
| `type` | `"participant:update"` | discriminator |
| `requestId`, `roomId`, `sourceUserId` | strings | envelope |
| `paused` | bool? | sender's player paused |
| `loading` | bool? | sender's player buffering |
| `error` | string \| null? | sender's playback error; explicit `null` or `""` clears; absent means no change |
| `currentTimeMs` | number? | sender's playhead, finite and `>= 0` |

`error` uses the three-state decoder `crate::tri_state::opt_opt`: absent → `None` (no
change), `null` → `Some(None)` (clear), string → `Some(Some(text))`.

### Gate, limits, validation

- No gate: `participant:update` is absent from `op_class_for`, so every joined
  member may patch their own presence row.
- Bucket `participant_update`: 30 cells, 1 per 500 ms per `(room, user)`.
- Reducer validation (`apply_participant_update`):
  - the sender must be a participant (`participants[user_id]`), else
    `invalid_payload`;
  - `currentTimeMs` non-finite or negative → `invalid_payload`;
  - `error` text longer than `MAX_ERROR_LEN` (300 chars) → `invalid_payload`;
    whitespace-only text clears the error.

### Handler chain

`handle_participant_update` (`crates/ws/src/inbound/presence_media.rs`):
room = envelope slug else joined room (`invalid_payload` when neither);
`actor = sock.user_id`; `backend.update_room(room, apply_participant_update)`;
then `presence_batch_event(&room, presence_entries(&saved))` published with
`FanoutEvent::room`. Presence entries are sorted by `connectedAt` then id, so
the strip does not reorder between batches.

`loading: true` sets `loadingSinceMs = now` on the transition into loading (a
repeated `true` keeps the original start), `loading: false` zeroes it. The
ticker's buffering wait reads that stamp (`room::playback::wait`).

### Resulting messages and store writes

| Message | Recipients |
| --- | --- |
| `presence:batch` | room (immediately, plus the 250 ms ticker cadence) |
| `room:error invalid_payload` / `room_not_found` / `internal` | sender |

Store: one CAS update writing `participants[user].presence.*` and
`updatedAt`. No `revision` bump (presence is not structure), so no
`room:control` follows.

### Web reaction

`usePresenceReporter` polls the player every 500 ms and sends when the state
flips (paused/loading/error), when the playhead drifts ≥ 750 ms from the last
send, or every 2000 ms as a heartbeat; it sends `IDLE_PRESENCE`
(`paused: true, currentTimeMs: 0`) when there is no player; a player that has no state
yet gets no send until it reports one. It is gated on
`isJoined()` (open + first snapshot) **and** `canSend()` (owner/co-host), so
the web client never sends presence as a guest even though the server would
accept it.

`room` store `onPresence` stores `payload.entries`; `buildPresenceUsers` joins
the entries with the snapshot participants for names/roles and renders `--:--`
for a missing position.

## `seek:preview`

### Wire shape

| Field | Type | Meaning |
| --- | --- | --- |
| `active` | bool | required; `true` sets, `false` clears |
| `targetMs` | number? | required when `active`; finite, `0..=86_400_000` |

`targetMs` uses the lenient finite decoder: a non-number reads as absent.

### Gate, limits, validation

- Gate: mutate (owner or co-host).
- Bucket `seek_preview`: 480 cells, 1 per 50 ms.
- Reducer `apply_seek_preview`: sender must be a participant; `active: false`
  clears `playback.seekPreview` without inspecting `targetMs`; `active: true`
  requires `targetMs` in range, then writes
  `SeekPreview {userId, targetMs, active: true, updatedAt}`.

### Handler chain and results

`handle_seek_preview` → `update_room` → on success
`playback::control_event(&saved, now)` published with `FanoutEvent::room`.
`room:control` (playback shape) goes to every member; the sender's own frame
comes back through its subscription. The playback anchor never moves.

Errors: `invalid_payload`, `room_not_found`, `internal`, `unauthorized`,
`rate_limited`.

Web: `useRoomPlayback.sendSeekPreview(active, targetMs)` — gated on
`canSend()`, connected, and snapshot seen. The store's `onControl` reads
`toSeekPreview(message)` and shows another viewer's scrub
(`room-seek-preview.ts`, 5 s timer) only when the user id differs from
`selfUid`; an explicit `active: false` clears the overlay.

## `cursor:point`

### Wire shape

| Field | Type | Meaning |
| --- | --- | --- |
| `active` | bool | required; `true` places/moves, `false` clears the sender's marker |
| `x` | number? | required when `active`; finite, `0..=1` inside the picture rect |
| `y` | number? | required when `active`; same bounds |

### Gate, limits, validation

- No gate: `cursor:point` is absent from `op_class_for`; any joined member,
  guests included, may point.
- Bucket `cursor_point`: 60 cells, 1 per 50 ms.
- Reducer `apply_cursor_point` (`crates/schema/src/room/rules/presence/cursor.rs`):
  sender must be a participant; `active: true` needs both coordinates in
  `0..=1`, then inserts `playback.pointers[sender]`; `active: false` removes
  only the sender's entry. Either way every pointer older than
  `CURSOR_POINT_TTL_MS` (3 000 ms) is pruned.

### Handler chain and results

`handle_cursor_point` → `update_room` → `control_event` published to the room.
No `revision` bump (only `updatedAt` and the CAS revision), no anchor
change. Errors as above.

Web: `useCursorPointer` follows the activation held over the picture, throttles
sends (`CURSOR_POINT_SEND_INTERVAL_MS`), keeps a heartbeat
(`CURSOR_POINT_HEARTBEAT_MS`) while a pointer is shown, normalizes positions to
the picture rect, and sends `active: false` on release, leaving the picture,
blur, or tab hide. `sendCursorPoint` is gated on connected + snapshot seen.
`useRemotePointers` (`stores/room-pointers.ts`) replaces its set from each
`room:control` frame's `pointers` and fades entries out at the TTL on the
server-clock estimate.

## `viewer:media:preferences`

### Wire shape

| Field | Type | Meaning |
| --- | --- | --- |
| `itemId` | string? | playlist item; must exist |
| `streamId` | string \| null? | rendition choice; `null` clears |
| `textTrackId` | string \| null? | caption choice; `null` clears (the wire cannot store "off") |
| `audioTrackId` | string \| null? | audio-track choice; `null` clears |

The three choice fields are three-state (`crate::tri_state::opt_opt`).

### Gate, limits, validation

- Gate: mutate. Despite the message name ("viewer"), guests get
  `unauthorized`; the web client only sends it for owner/co-host.
- Bucket: none.
- Reducer `apply_viewer_preferences`:
  - `itemId` trimmed, 1–128 chars, and must exist in `state.playlist` →
    `invalid_payload` otherwise;
  - at least one of the three choice keys must be present (`Some`, including
    `Some(None)`), else `invalid_payload`;
  - each chosen id is trimmed and bounded to 1–128 chars;
  - the entry is stored in `participants[sender].presence.preferences[itemId]`
    with a strictly increasing `updatedAt` (a tie would let eviction drop the
    newest entry);
  - at most `MAX_VIEWER_PREFERENCES` (50) items per viewer, oldest `updatedAt`
    evicted first.

### Resulting messages and store writes

| Message | Recipients |
| --- | --- |
| (none on success) | — |
| `room:error invalid_payload` / `room_not_found` / `internal` / `unauthorized` | sender |

Store: one CAS update. The choice is private: no fan-out. Other clients see it
only in the next `room:snapshot` (the snapshot carries full participants) —
and presence batches do **not** carry `preferences` in a form the web client
uses for other viewers.

Web: `useViewerMediaPreferences` parses each item's `mediaStreams`,
`textTracks`, `audioTracks` from `room:snapshot`, reads the viewer's own stored
preferences from `participants[self]`, and sends on change
(`chooseStream`, `chooseCaption`, `chooseAudio`), gated on `canSend()`. The
chosen non-default stream surfaces as `preferredSrc` for the player. The stream
list is the chosen audio track's own ladder (`audioTracks[].streams`) when that
track has one, else the item's `mediaStreams`.
