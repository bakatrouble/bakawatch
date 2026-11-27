# Transport: from frame to handler

Source: `crates/ws/src/transport/*`, `crates/ws/src/inbound/mod.rs`,
`crates/ws/src/lib.rs`, `crates/realtime/src/dispatch/router/*`,
`crates/realtime/src/room/gate.rs`, `crates/ratelimit/src/room.rs`,
`crates/schema/src/ws/**`.

## Module map

```mermaid
flowchart TD
    A["GET /api/ws"] --> B["ws_handler"]
    B --> C["handle_socket"]
    C --> D["next_event"]
    D --> E["text_frame / binary_frame"]
    D --> F["fanout"]
    D --> G["Tick: ping / pong timeout"]
    D --> H["Shutdown watch"]
    E --> I["dispatch_inbound_envelope"]
    I --> J["dispatch_direct"]
    I --> K["Router::route"]
    K --> L["route handlers"]
    F --> M["FanoutEvent::delivers_to"]
    M --> N["apply_targeted_notice"]
    N --> O["out_tx"]
```

## Upgrade and socket setup

`router(state)` in `crates/ws/src/lib.rs` mounts `GET /api/ws` on
`transport::ws_handler`. `ws_handler` (`crates/ws/src/transport/mod.rs`)
returns `503 Service Unavailable` when `state.is_draining()`, otherwise calls
`ws.on_upgrade(handle_socket)`.

The session-cookie user is read before the upgrade by the `MaybeSession`
extractor (`crates/ws/src/inbound/mod.rs`), which clones the
`tower_sessions::Session` out of the request extensions. Without the session
layer the socket can join anonymously only.

`handle_socket` (`crates/ws/src/transport/socket.rs`) per connection:

1. Splits the socket into sink and stream.
2. Creates `out_tx`/`out_rx`, an mpsc channel of `SocketConfig::outbound_cap`
   slots (default `OUTBOUND_QUEUE_CAP` = 64).
3. Subscribes to the hub fan-out (`state.subscribe()`, broadcast capacity
   `FANOUT_CAPACITY` = 1024) and to the shutdown watch.
4. Creates `RequestIdDedupe` (`dedupe_cap`, default 256).
5. Allocates a `SocketId` from the registry and a `SocketState`
   (`id`, empty `rooms`, `user_id: None`, `session_kind: Room`, `role: Guest`,
   `caller: None` — a fresh socket is fail-closed for mutations).
6. Spawns the writer task, which drains `out_rx` into the sink and then sends
   exactly one close frame taken from a oneshot filled by `close_socket`.
7. Runs the forwarder loop: `next_event` selects on the frame stream, a
   `ping_interval` (20 s) ticker, the fan-out receiver, and the shutdown
   watch.

## Frame dispatch

`LoopEvent::run` (`crates/ws/src/transport/frame.rs`) handles:

| Event | Action |
| --- | --- |
| `Message::Text` | `text_frame` |
| `Message::Binary` | `binary_frame` → `handle_binary_chunk` (`local-media:chunk` fast path) |
| `Message::Ping` | queue a `Pong` with the same payload |
| `Message::Pong` | queue `session:clock` (`clock_after_pong`) |
| `Message::Close` | end with code 1000, no reply wait |
| stream error / end | end with 1000, no reply wait |
| Tick | if `last_pong` older than `pong_timeout` (30 s) close 1001; else queue `Ping("bakawatch")` |
| Fanout event | filter, apply targeted notice, queue |
| Shutdown | close 1012 "server draining" |

Binary frames skip the typed `ClientMessage` parse and the `requestId` dedupe:
they are parsed by the media relay (`parse_chunk_frame`) and dropped when
malformed.

### Text frame path

1. `serde_json::from_str::<Value>` — an unparsable frame returns `None` from
   `text_frame` and is dropped with no reply.
2. `serde_json::from_value::<ClientMessage>` — the tagged union in
   `crates/schema/src/ws/client/message.rs` (`#[serde(tag = "type")]`,
   `rename_all = "camelCase"` on the enum, explicit `#[serde(rename = …)]` per
   variant). A frame whose `type` is a string but whose body does not fit
   answers `room:error` / `invalid_payload` through `nack_unparsable`, which
   also runs the `requestId` dedupe first (a duplicate id is dropped without a
   nack). A frame with no string `type` is ignored.
3. `msg.request_id()` → `RequestIdDedupe::insert`. `false` (a duplicate)
   means: no ack, no dispatch. The dedupe set is per socket, bounded at 256
   ids, oldest evicted (`crates/ws/src/transport/queue.rs`).
4. A `ws.inbound` telemetry span is created with the message type and the room
   slug (`room_for_message`), then `dispatch_inbound_envelope` runs inside it.

`ClientMessage` accessors used by dispatch:

- `message_type()` — the wire string (`"room:join"`, `"local-media:webrtc:signal"`,
  …), one arm per variant.
- `room_slug()` — `Envelope::room_slug()` (trimmed, non-empty) for every
  variant except `local-media:chunk`, which returns `None`.
- `source_user_id()` — `Envelope::source_user()`; for `local-media:chunk` it
  reads the inline `sourceUserId`.
- `rate_limit_kind()` — the WS bucket, if any (see below).

### Dispatch entry

`dispatch_inbound_envelope` (`crates/ws/src/inbound/mod.rs`):

```mermaid
flowchart TD
    A["ClientMessage"] --> B{"dispatch_direct handled it?"}
    B -- yes --> C["return handler result"]
    B -- no --> D["room = envelope roomId or first joined room"]
    D --> E["user = sock.user_id or sourceUserId or join.userId"]
    E --> F["key = RoomUser{room,user} when both"]
    F --> G["Router::route(type, kind, key, session_kind, role)"]
    G --> H{"RouteOutcome"}
    H -- Reply --> I["send room:error on sender"]
    H -- Join/Playback/Playlist/... --> J["run_route -> handler"]
    J --> K{"typed payload matched?"}
    K -- no --> L["room:error invalid_payload on sender"]
    K -- yes --> M["handler fans out and/or replies"]
```

`room_for_message` = `msg.room_slug()` or the first entry of `sock.rooms`.
`rate_limit_user` = `sock.user_id` or `msg.source_user_id()` or
`room:join`'s `userId`, filtered to non-blank. Because a `HashSet` iteration
picks "the first joined room", a socket that joined several rooms (not done by
the web client, which re-joins on rename rather than adding a room) gets an
arbitrary one.

`dispatch_direct` intercepts four types that have no router handler:
`room:delete`, `local-media:chunk`, `local-media:ready`,
`viewer:remint`. All four do their own
`gate::authorize` where a gate applies.

## Router: rate bucket, gate, handler

`Router::route` (`crates/realtime/src/dispatch/router/mod.rs`) runs, in order:

1. **Rate bucket** — when `message_type.rate_limit_kind()` is `Some(kind)` and
   the `(room, user)` key exists. Without a key (unjoined socket, no identity)
   no bucket is consulted and the message flows on. Denial returns
   `RouteOutcome::Reply([room:error rate_limited with retryAfterMs])`.
2. **Role gate** — `gate::authorize(session_kind, role, msg_type)`.
   - `OpClass::Mutate` → `can_mutate` = `role ∈ {Owner, Moderator}` on every
     session kind. Covered types: the five `playback:*` mutators, the two
     `sponsorblock:*`, `playlist:select`, `playlist:item:error`,
     `playlist:item:duration`, `playlist:item:title`, `playlist:preview`,
     `seek:preview`, `viewer:media:preferences`, `local-media:chunk`,
     `local-media:ready`.
   - `OpClass::ManageSecurity` → `Role::Owner` only: `room:delete`.
   - `None` (never gated): `room:join`, `playlist:advance`,
     `participant:update`, `cursor:point`, `viewer:remint`,
     `local-media:webrtc:signal`, and unknown types.
3. **Handler match** — `HandlerId::for_message_type`:

| `type` | Outcome |
| --- | --- |
| `room:join` | `Join` |
| `playback:play/pause/seek/rate`, `sponsorblock:cancel/undo` | `Playback(op)` |
| `playlist:select/advance/item:error/item:duration/item:title` | `Playlist` |
| `playlist:preview` | `PlaylistPreview` |
| `local-media:webrtc:signal` | `Signal` |
| `participant:update` | `ParticipantUpdate` |
| `seek:preview` | `SeekPreview` |
| `cursor:point` | `CursorPoint` |
| `viewer:media:preferences` | `ViewerPreferences` |
| anything else | `Reply([room:error invalid_payload])` |

`run_route` maps each outcome to a handler and, for `InvalidPayload` (a typed
payload that does not match the routed variant — defensive, the transport
parse already matched), answers `invalid_payload`.

### WS buckets (`crates/ratelimit/src/room.rs`)

GCRA, one keyed limiter per kind, keyed by `RoomUser { room, user }`.

| `MessageKind` | Types | Burst cells | Replenishment | Sustained |
| --- | --- | --- | --- | --- |
| `SeekPreview` | `seek:preview` | 480 | 1 per 50 ms | 20/s |
| `PlaybackSeek` | `playback:seek` | 600 | 1 per 10 ms | 100/s |
| `PlaybackToggle` | `playback:play`, `playback:pause` (shared) | 20 | 1 per 250 ms | 4/s |
| `ParticipantUpdate` | `participant:update` | 30 | 1 per 500 ms | 2/s |
| `CursorPoint` | `cursor:point` | 60 | 1 per 50 ms | 20/s |
| `WebrtcSignal` | `local-media:webrtc:signal` | 60, cost 4 per message | 1 per 333 ms | 15 msgs per 20 s |
| `PlaylistPreview` | `playlist:preview` | 30 | 1 per 2 s | 0.5/s |

Two doc comments in `crates/schema/src/ws/client/mod.rs` disagree with these
constants: `MessageKind::PlaybackSeek` says "60 per 6 s" (actual: 600 cells,
one per 10 ms) and `PlaybackToggle` says the same bucket covers a "double
click"; the constants above are what runs.

## Reply path and fan-out

Two mechanisms carry everything the server sends:

Both carry typed `ServerMessage` values, never JSON built ad hoc: every
emitter constructs a variant and the transport serialises it with
`ServerMessage::into_text()`.

1. **Direct reply** — `send_values(out_tx, Vec<ServerMessage>)` writes each
   message as a text frame into the socket's own queue. Used for `room:error`
   nacks, `session:clock`, `room:snapshot` and `session:capabilities` on join,
   `room:join:rejected`, `playlist:preview:result`, and the
   `local-media:ready` / `session:capabilities` replies. `send_values` records
   a nack counter (`bakawatch_telemetry::ws_span::record_nack`) when the
   message is `ServerMessage::RoomError` (`payload.code`), and `reply_code`
   reads the router's reply code off the same variant.
2. **Fan-out** — handlers build a `FanoutEvent` and publish it on the hub's
   in-process `tokio::sync::broadcast` channel
   (`crates/realtime/src/hub/fanout.rs`). Every socket holds one receiver; the
   sender's own socket is a subscriber too, so it sees its own room events.

`FanoutEvent` (`crates/schema/src/shared/fanout.rs`):

`value` is a `ServerMessage`; the constructors take it by value.

| Constructor | `room_id` | `target_user_id` | Reach |
| --- | --- | --- | --- |
| `broadcast(value)` | `None` | `None` | every socket (tests/floods) |
| `room(id, value)` | `Some(id)` | `None` | sockets that joined `id` |
| `room_target(id, user, value)` | `Some(id)` | `Some(user)` | the target user's sockets in `id` |

`delivers_to(rooms, user_id)` drops an event when the socket has not joined
the room, or when `target_user_id` is set and differs from the socket's
`user_id`. A socket with `user_id: None` never receives a targeted event.

`FrameContext::fanout` (`crates/ws/src/transport/frame.rs`):

1. `Lagged(_)` → the event is skipped (the socket keeps running).
   `Closed` → close 1000.
2. `delivers_to` filter.
3. `notices::apply_targeted_notice` (`crates/ws/src/transport/notices.rs`) —
   only for events that carry both a room and a target user, matched on the
   `ServerMessage` variant:
   - `ServerMessage::RoomKicked` → remove the room from `sock.rooms` and
     `registry.leave(room, socket)` *before* the frame is forwarded, so no
     later room event reaches the socket.
   - `ServerMessage::SessionCapabilities` → set `sock.role` from the typed
     payload, so the server-side gate for later commands uses the new role.
4. If the event is `ServerMessage::RoomDeleted`, queue `value.into_text()` and
   then end the socket with close code 1000 "room deleted". That frame is the
   last one the socket sends.
5. Otherwise queue `value.into_text()`.

Every producer uses `try_send`; a full queue ends the socket with close code
1013 "outbound queue full" (`send_or_close`, `SocketExit::queue_full`).

## Close codes

| Code | Reason string | Trigger |
| --- | --- | --- |
| 1000 | `bye` | peer close, stream end/error, fan-out channel closed |
| 1000 | `room deleted` | `room:deleted` delivered to the socket |
| 1001 | `pong timeout` | no pong within `pong_timeout` |
| 1012 | `server draining` | shutdown watch / drain flag |
| 1013 | `outbound queue full` | any `try_send` on a full queue |

`CLOSE_HANDSHAKE_TIMEOUT` = 2 s: after queueing the close frame the server
reads until the peer's close reply, so the frame is not lost to a TCP RST.

## Teardown

`close_socket` (`crates/ws/src/transport/close.rs`) runs once per socket:

1. `local_media::provider_socket_closed` — drop the socket from every media it
   served (`ProviderTable::socket_gone`), so a closed owner tab reads as
   offline.
2. `registry.leave_all(socket)` — remove the socket from every room; returns
   `(room, user)` pairs whose user has no other socket left.
3. `note_participants_left` — for each such pair, remove the participant row
   and fan out a fresh `presence:batch` immediately
   (`crates/realtime/src/hub/departure.rs`).
4. `note_rooms_quiet` — stamp `emptySince` on rooms that are now empty
   (`RoomHub::note_rooms_quiet`).
5. Send the close frame to the writer, drop `out_tx`, await the writer, and
   complete the closing handshake when the exit wants a reply.

The per-room ticker notices `registry.is_empty(room)` and exits within one
250 ms tick, evicting the room cache entry.

## Store seam used by every handler

`RoomBackend` (`crates/realtime/src/hub/backend.rs`) is the only room-state
seam: `handle_join` → `store_join::handle_join_live`, `load` →
`store.live.get_state`, `update_room` → `room_state_update`
(`crates/realtime/src/room/store.rs`).

`room_state_update` is a read-modify-CAS loop, at most
`ROOM_STATE_CAS_MAX_ATTEMPTS` = 8 attempts:

1. `store.live.get_state(room)` → `None` is `RoomStateUpdateError::NotFound`.
2. Clone, run `mutate`. `Err(E)` → `Mutate(E)` (no retry, no write).
3. If the clone equals the loaded record, return `(loaded, value)` with no
   write, no revision bump, and no publish.
4. `revision = expected + 1`, then `store.live.cas_state(room, expected, next)`
   (`crates/store/src/repos/live/mod.rs`): durable SQL half CAS when it
   changed, ephemeral Valkey half CAS on `room:{id}:state`, then
   `publish(&saved)` on the room's state channel
   (`{"revision": N, "state": {...}|null}`, inline state only when it fits
   `STATE_PUBLISH_MAX_BYTES`).
5. `Conflict` → retry while attempts remain, else `RoomStateUpdateError::Conflict`.

Handlers map the error variants to `room:error` codes:

| Error | Code |
| --- | --- |
| `Mutate(_)` | `invalid_payload` |
| `NotFound` | `room_not_found` |
| `Conflict`, `Store(_)`, `Unavailable`, other | `internal` |

The Valkey publish feeds the per-room `RoomCache` subscriber
(`crates/realtime/src/hub/room_cache.rs`), which the ticker reads instead of
issuing a `GET` four times a second. The publish is *cache invalidation*, not
the socket fan-out: sockets are served only by the in-process `Fanout`
broadcast.

## Telemetry spans

- One `ws.inbound` span per dispatched message; `room` and `ws_outcome` are
  recorded (`crates/ws/src/inbound/mod.rs`, `dispatch_inbound_envelope`).
  Outcomes: `join`, `playback`, `playlist`, `playlist_preview`, `signal`,
  `participant_update`, `seek_preview`, `cursor_point`,
  `viewer_preferences`, `invalid_payload`, or the reply's `room:error` code.
- `nack_unparsable` records `ws_outcome = invalid_payload` and the nack
  counter.
- `log_dispatch` emits one debug line per message with type, outcome, elapsed
  ms, and the redacted room/user ids.
