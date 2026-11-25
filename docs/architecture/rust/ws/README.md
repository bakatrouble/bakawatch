# `bakawatch-ws` — WebSocket transport

Crate path: `crates/ws`. Package `bakawatch-ws`, version 0.1.0.

The crate owns the `GET /api/ws` upgrade, the per-socket loop (heartbeat,
outbound queue, `requestId` dedupe, drain-aware close) and the inbound
dispatch into the realtime engine. Message shapes live in
`bakawatch-schema::ws`; the room engine, registry, cache and ticker live in
`bakawatch-realtime::hub`; WS rate-limit buckets live in
`bakawatch-ratelimit::room`; session→account resolution comes from
`bakawatch-auth::session::accounts`.

## Files

| File | Contents |
| --- | --- |
| [01-transport.md](01-transport.md) | `transport/mod.rs`, `socket.rs`, `frame.rs`, `close.rs`, `heartbeat.rs`, `queue.rs`, `notices.rs`; socket state diagram |
| [02-inbound.md](02-inbound.md) | `inbound/mod.rs`, `join.rs`, `local_media.rs`, `playback.rs`, `playlist.rs`, `presence_media.rs`, `cursor_point.rs` |
| [03-lib-signal.md](03-lib-signal.md) | `lib.rs` (`WsState`, the router), `signal.rs` (WebRTC signaling passthrough) |

## Module map

```mermaid
flowchart TD
    lib["lib.rs"] --> inbound["inbound/mod.rs"]
    lib --> transport["transport/mod.rs"]
    lib --> signal["signal.rs"]
    transport --> socket["transport/socket.rs"]
    transport --> frame["transport/frame.rs"]
    transport --> close["transport/close.rs"]
    transport --> heartbeat["transport/heartbeat.rs"]
    transport --> queue["transport/queue.rs"]
    transport --> notices["transport/notices.rs"]
    socket --> frame
    socket --> close
    frame --> inbound
    frame --> notices
    inbound --> join["inbound/join.rs"]
    inbound --> localmed["inbound/local_media.rs"]
    inbound --> playback["inbound/playback.rs"]
    inbound --> playlist["inbound/playlist.rs"]
    inbound --> presence["inbound/presence_media.rs"]
    inbound --> cursor["inbound/cursor_point.rs"]
    inbound --> signal
```

## Constants

| Constant | Location | Value |
| --- | --- | --- |
| `OUTBOUND_QUEUE_CAP` | `transport/queue.rs` | `64` |
| `RECENT_REQUEST_IDS_CAP` | `transport/queue.rs` | `256` |
| `PING_INTERVAL` | `transport/heartbeat.rs` | `20s` |
| `PONG_TIMEOUT` | `transport/heartbeat.rs` | `30s` |
| `CLOSE_QUEUE_FULL` | `transport/mod.rs` | `1013` (try again later) |
| `CLOSE_DRAINING` | `transport/mod.rs` | `1012` (service restart) |
| `CLOSE_PONG_TIMEOUT` | `transport/mod.rs` | `1001` (endpoint going away) |
| `CLOSE_HANDSHAKE_TIMEOUT` | `transport/mod.rs` | `2s` |
| `SDP_MAX_LEN` / `CANDIDATE_MAX_LEN` / `SDP_MID_MAX_LEN` / `SDP_MLINE_INDEX_MAX` | `signal.rs` | 256 KiB / 8 KiB / 64 / 64 |
| `USER_ID_MAX_LEN` / `LOCAL_MEDIA_ID_MAX_LEN` | `signal.rs` | 128 / 128 |

## Socket lifecycle (overview)

```mermaid
sequenceDiagram
    participant C as client
    participant AX as "axum /api/ws"
    participant H as "transport::ws_handler"
    participant S as "transport::handle_socket"
    participant W as "spawn_writer task"
    participant FO as "fanout broadcast"
    participant R as "realtime engine"
    C->>AX: GET /api/ws Upgrade
    AX->>H: request + MaybeSession
    alt server draining
        H-->>C: 503
    else
        H->>S: on_upgrade(handle_socket)
        S->>S: split socket, mpsc queue (64), subscribe fanout + shutdown
        S->>W: spawn writer(sink, out_rx, close_rx)
        S->>S: interval(PING_INTERVAL)
        loop forwarder loop
            S->>S: select frame / tick / fanout / shutdown
            alt inbound text frame
                S->>S: parse ClientMessage, dedupe requestId
                S->>R: dispatch_inbound_envelope
                R-->>S: outbound events (try_send)
            else heartbeat tick
                S->>S: pong timeout check, then Ping
            else fanout event
                S->>S: filter by room/user, apply targeted notice
                S->>S: queue text frame
            end
            S->>W: mpsc try_send
        end
        S->>S: close_socket: leave rooms, announce departures
        S->>W: send close frame via oneshot, drop sender
        W->>C: Close frame
        S->>C: closing handshake (read peer close, 2 s cap)
    end
```

## Dependencies

From `crates/ws/Cargo.toml`: `bakawatch-schema`, `bakawatch-realtime`,
`bakawatch-auth`, `bakawatch-telemetry`, `bakawatch-ratelimit`, `axum`,
`futures-util`, `serde_json`, `tokio`, `tower-sessions`, `tracing`.

## Workers seen

| File | Function | Task |
| --- | --- | --- |
| `crates/ws/src/transport/socket.rs` | `spawn_writer` | `tokio::spawn` of the writer task that owns the split sink, drains the outbound queue and emits exactly one close frame. |
| `crates/ws/src/transport/socket.rs` | `handle_socket` | The forwarder loop itself. It runs as the axum `on_upgrade` future, not as a separately spawned task. |
| `crates/ws/src/inbound/join.rs` | `announce_join` | Calls `bakawatch_realtime::hub::ticker::ensure_started(room, hub)` — starts the room ticker task owned by the realtime crate. |
