# 05 — Socket transport tasks

Every WebSocket connection runs two tasks: a forwarder that owns the inbound
stream and decides the close, and a writer that owns the outbound sink. A third
"worker" lives inside the forwarder: the ping ticker. For local-file playback,
one request handler also parks on a oneshot while the provider answers.

Files: `crates/ws/src/transport/` (`socket.rs`, `frame.rs`, `close.rs`,
`heartbeat.rs`, `queue.rs`, `notices.rs`), plus
`crates/media/src/local/serve.rs` for the parked read.

## Creation

`GET /api/ws` → `ws_handler` (`crates/ws/src/transport/mod.rs`). While draining
it answers 503; otherwise `ws.on_upgrade(handle_socket)`.

`handle_socket` (`socket.rs`):

```mermaid
flowchart TD
  A["upgrade"] --> B["split into sink + stream"]
  B --> C["mpsc channel outbound_cap (64)"]
  C --> D["fanout_rx = hub.subscribe()"]
  D --> E["shutdown_rx = hub.shutdown_watcher()"]
  E --> F["RequestIdDedupe (256 ids)"]
  F --> G["alloc socket id, log ws connected"]
  G --> H["spawn writer task"]
  H --> I["interval ping_interval (20s)"]
  I --> J["forwarder loop"]
```

## Socket forwarder

Lifetime: one socket. The task is the one created by `on_upgrade`; it ends by
returning `SocketExit` and running `close_socket`.

### Trigger — four select arms

`next_event` (`frame.rs`):

```mermaid
flowchart TD
  S["tokio::select!"] --> A["stream.next() → Frame"]
  S --> B["ticker.tick() → Tick"]
  S --> C["fanout_rx.recv() → Fanout"]
  S --> D["shutdown_rx.changed() → Shutdown"]
```

After every handled event the loop checks `state.is_draining()` and, if set,
exits with close code 1012.

### Algorithm

```mermaid
flowchart TD
  E["event"] --> F{"kind"}
  F -->|"Frame text"| T["parse JSON, dedupe requestId, dispatch_inbound_envelope"]
  F -->|"Frame binary"| B["handle_binary_chunk (local-media:chunk)"]
  F -->|"Frame ping"| P["queue Pong"]
  F -->|"Frame pong"| C["heartbeat.clock_after_pong → session:clock"]
  F -->|"Frame close"| X1["exit 1000 bye"]
  F -->|"Frame err/EOF"| X1
  F -->|"Tick"| H{"last_pong older than 30s?"}
  H -->|"yes"| X2["exit 1001 pong timeout"]
  H -->|"no"| PI["queue Ping, remember ping time"]
  F -->|"Fanout"| G{"Lagged?"}
  G -->|"yes"| N["ignore"]
  G -->|"Closed"| X1
  G -->|"event"| D2{"delivers_to rooms + user?"}
  D2 -->|"no"| N
  D2 -->|"yes"| NT["apply targeted notice (kick / capabilities)"]
  NT --> RD{"room:deleted?"}
  RD -->|"yes"| X3["send frame then exit 1000 room deleted"]
  RD -->|"no"| SND["try_send frame"]
  SND -->|"queue full"| X4["exit 1013 queue full"]
  F -->|"Shutdown"| X5["exit 1012 server draining"]
```

Details worth knowing:

- **Dedupe**: a repeated `requestId` is silently ignored (no ack, no dispatch);
  an unparsable frame with a `type` field is answered `invalid_payload` once.
  The dedupe set is bounded at 256 ids.
- **Fan-out filter**: `FanoutEvent::delivers_to` drops events for rooms this
  socket did not join and events targeted at another user. `Lagged` is ignored
  — the socket silently misses those events.
- **Notices**: `room:kicked` removes the room from `sock.rooms` and from the
  registry before the frame is forwarded; a targeted `session:capabilities`
  updates `sock.role`.
- **Room deletion**: the `room:deleted` frame is queued first, then the loop
  exits with `wait_for_reply = true`, so the socket delivers it before closing.
- **Backpressure**: every producer uses `try_send`. A full 64-slot queue closes
  the socket with 1013 rather than blocking the publisher.

### Messages it sends

| Message | When |
|---------|------|
| `session:clock` | after each client pong; carries `serverNowMs` and `rttMs` (elapsed since the ping) |
| Pong (control frame) | on each client ping |
| Ping `"bakawatch"` (control frame) | every 20 s tick |
| any S2C JSON frame | fan-out events that pass the room/target filter |
| Close frame | exactly one, emitted by the writer |

With `PING_INTERVAL = 20 s`, a healthy client receives one `session:clock`
about every 20 s (one per pong). `web/src/composables/useRoomFeed.ts` describes
the cadence as "~1/s"; the server constant is 20 s. The client does not send
pings of its own.

### Side effects

- Registry membership and presence rows are touched only on close (`close_socket`),
  not by the loop.
- Local-media provider bookkeeping is touched by `local-media:ready` /
  `local-media:unready` handlers, and by close.
- Logs: `info` "ws connected" / "ws disconnected" with socket id, close code
  and room count; per-message spans from the dispatch layer.

### How it stops

Every exit is written to the `oneshot` close channel:

| Trigger | Code | Waits for peer reply |
|---------|------|----------------------|
| peer close / EOF / read error | 1000 `bye` | no |
| no pong within 30 s | 1001 `pong timeout` | yes |
| server draining | 1012 `server draining` | yes |
| outbound queue full | 1013 `outbound queue full` | yes |
| `room:deleted` delivered | 1000 `room deleted` | yes |

`close_socket` then:

1. `provider_socket_closed(hub, sock.id)` — removes this socket from every
   local-media provider entry.
2. `registry.leave_all(sock.id)` — returns `(room, user)` pairs whose last
   socket left.
3. `note_participants_left` — drops those participant rows and publishes a
   `presence:batch` immediately instead of waiting for the ticker.
4. `note_rooms_quiet` — stamps `empty_since_ms` on rooms with no members left.
5. Sends the close frame through the oneshot, drops the queue sender, awaits
   the writer (which emits the frame), and, when `wait_for_reply`, reads until
   the peer's close or `CLOSE_HANDSHAKE_TIMEOUT` (2 s) expires.

Failure behaviour: a socket that never reads is closed by queue overflow; a
socket that never answers pings is closed by the pong timeout; a peer that
vanishes is detected by `stream.next()` returning `None`/`Err`.

## Socket writer

File: `socket.rs` `spawn_writer`.

```mermaid
flowchart TD
  A["recv outbound message"] -->|"Some"| B["sink.send"]
  B -->|"error"| Z["return: writer ends"]
  B -->|"ok"| A
  A -->|"None (queue closed)"| C["await close oneshot"]
  C -->|"frame"| D["send one Close frame"]
  C -->|"sender dropped"| E["send Close 1000 bye"]
  D --> F["drop sink"]
  E --> F
```

- The writer is the only holder of the sink, so all frames are written in queue
  order.
- Exactly one close frame is sent. A second `sink.close()` used to race the
  peer's close reply and cause TCP resets; the code documents that and sends
  only `Message::Close`.
- It stops when the forwarder drops the queue sender (normal) or when the TCP
  write fails (early return, no close frame).

## Heartbeat and clock

File: `heartbeat.rs`, state in `frame.rs` `Heartbeat`.

- `Heartbeat { last_pong: Instant, last_ping_at: Option<Instant> }`.
- On a tick: if `last_pong.elapsed() > pong_timeout` (30 s) the socket exits;
  otherwise `last_ping_at = now` and a Ping is queued.
- On a pong: `last_pong = now`, `rtt_ms = last_ping_at.elapsed()`, and a
  `session:clock` frame is built with `now_ms()` and that RTT. The client
  applies the half-RTT correction; the server only reports the two numbers.
- Missed ticks use `MissedTickBehavior::Delay`, so a blocked runtime does not
  produce a burst of pings.

## Parked local-file read (request path, not a task)

`crates/media/src/local/serve.rs` `read_block_from_provider` shows the only
place the transport waits for a client to act:

```mermaid
sequenceDiagram
  participant HTTP as range route
  participant P as PendingChunks
  participant F as fan-out
  participant WS as provider socket
  HTTP->>P: begin() → requestId + oneshot
  HTTP->>F: publish local-media:read (targetUserId = owner)
  F->>WS: frame
  WS->>P: local-media:chunk → complete(requestId)
  P-->>HTTP: bytes
  Note over HTTP,P: timeout = provider_timeout, then cancel()
```

- Missed, late or duplicate chunks are dropped (`complete` returns `false`), and
  the waiter cancels its entry on timeout.
- A block that arrives is written to the block cache (`media ... block_put`)
  before it is served.
- The waiting future is the HTTP request itself; nothing is spawned.

## Related

- Ticker and subscriber: [02](02-room-runtime.md)
- Resolve snapshots the forwarder delivers: [03](03-resolve-workers.md)
- Close/registry helpers: `crates/realtime/src/hub/rooms.rs`,
  `crates/realtime/src/hub/departure.rs`
