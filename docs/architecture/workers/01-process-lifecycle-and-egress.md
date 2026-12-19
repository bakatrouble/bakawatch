# 01 — Process lifecycle and the egress proxy

The startup order decides which workers exist at all, and the drop order
decides how they stop. This file covers both, then the egress proxy's four
kinds of task and the Sentry client.

## Startup order

`src/main.rs` `serve_inner` brings subsystems up in dependency order. Each
step either starts a worker or makes one startable later.

```mermaid
flowchart TD
  A["Cli::parse + config::load"] --> B["telemetry::init (Sentry client, fmt subscriber)"]
  B --> C["validate_config"]
  C --> D["start_egress: Proxy::start (accept loop)"]
  D --> E["ws_config, Store::connect"]
  E --> F["YtDlp::build (optional)"]
  F --> G["RoomHub::new (resolve queue worker)"]
  G --> H["RateLimitMetrics::new"]
  H --> I["spawn_resolve_reclaim (reclaim task)"]
  I --> J["spawn_room_sweep (sweep task)"]
  J --> K["build_app (proxy route builds StaleRefresh)"]
  K --> L["serve_app: bind, axum::serve"]
```

Facts behind the diagram:

- Telemetry is installed in `main` before `run_serve`, so the Sentry client
  exists for the whole serve phase; the returned `_telemetry` guard lives until
  `main` returns.
- `start_egress` runs before any HTTP client or yt-dlp handle is built. Its
  bound address is recorded once in a `OnceLock`
  (`crates/egress/src/endpoint.rs` `install`); a second, different address is
  a startup failure. Media and proxy clients then read
  `bakawatch_egress::endpoint::proxy_url()`.
- `RoomHub::new` immediately spawns the resolve queue worker with the test
  config; `with_serve_config` is called right after and spawns a replacement
  worker with the configured delay, dropping the first one's sender.
- `spawn_resolve_reclaim` and `spawn_room_sweep` are the only two workers the
  binary itself starts. Both receive `hub.shutdown_watcher()`.
- `build_app` constructs the media proxy route, whose `ProxyState.stale_hook`
  is `StaleRefresh::live(store, fanout, ws_config)`
  (`crates/api/src/routes/media/proxy.rs`). That is a plain struct, not a task; it
  spawns a task per stale response later.
- The WebSocket `WsState` is built here too, but sockets start only on
  `GET /api/ws` upgrades.

Per-room and per-socket workers are not started at boot:

| Worker | Started when |
|--------|--------------|
| Room ticker | first successful `room:join` in a room |
| Room-state subscriber | first ticker start for that room |
| Socket forwarder + writer | each successful web socket upgrade |

## Shutdown order

```mermaid
sequenceDiagram
  participant OS as SIGTERM/Ctrl-C
  participant AX as axum::serve
  participant HUB as RoomHub
  participant W as watch channel
  participant T as reclaim/sweep/ticker/subscriber
  participant MAIN as main
  OS->>AX: graceful shutdown future runs
  AX->>HUB: hub.drain()
  HUB->>W: send(true)
  W-->>T: receivers observe true
  T-->>T: break loop / return
  AX-->>MAIN: serve returns, new upgrades refused with 503
  MAIN->>MAIN: drop _egress (abort accept loop), drop _telemetry (close Sentry client)
```

Details:

- `wait_for_shutdown_signal` (`src/shutdown.rs`) waits for SIGTERM or Ctrl-C,
  with a Ctrl-C-only fallback if the SIGTERM handler cannot be installed.
- `hub.drain()` sets the same watch channel every socket observes. Upgrades
  after that point answer 503 (`crates/ws/src/transport/mod.rs` `ws_handler`).
- Socket close is drain-aware: the forwarder returns
  `SocketExit::new(CLOSE_DRAINING, "server draining", true)`, so a close frame
  is emitted and the closing handshake is completed (up to
  `CLOSE_HANDSHAKE_TIMEOUT`, 2 s).
- The ticker checks `state.is_draining()` only after its next 250 ms tick.
  The room-state subscriber selects on `shutdown.changed()`.
- The reclaim and sweep loops check the flag before each pass and also
  `select!` on it while sleeping, so they stop mid-sleep.
- The resolve queue worker is not signalled. It ends when the last
  `UnboundedSender` drops, which happens when the `RoomHub` is dropped at the
  end of `serve_app`. Jobs still in the queue at process exit are not run;
  nothing awaits them.
- `_egress` is a local in `serve_inner`; dropping `Proxy` aborts the accept
  task. Connection tasks it spawned are not tracked and are cancelled when the
  Tokio runtime shuts down.
- `_telemetry` drops last: dropping `TelemetryGuard` closes the Sentry client.

## Egress proxy

File: `crates/egress/src/proxy/`. `Proxy::start` binds the configured loopback
address and spawns `server::accept_loop`. Every media fetch (reqwest), every
yt-dlp extract, ffprobe and ffmpeg read goes through this proxy.

### Accept loop

Lifetime: process, until the `Proxy` handle is dropped (task aborted).

```mermaid
flowchart TD
  A["listener.accept()"] -->|"Ok stream"| B["tokio::spawn(serve(stream))"]
  B --> A
  A -->|"Err"| C["warn + sleep 100ms"]
  C --> A
```

- Each accepted connection gets its own task; failures are logged at debug
  with the peer address and the task ends.
- An accept error logs a warning and pauses 100 ms before retrying. There is
  no backoff growth and no failure budget: a permanently broken listener logs
  roughly ten warnings per second until the process stops.

### Per-connection tasks

One connection is served by `hyper::server::conn::http1::Builder`
(`server.rs` `serve`) with upgrades enabled. `handle` branches:

- **CONNECT** — parse authority and port (400 on either missing), run
  `guard_target` (blocked host/IP → 403, DNS failure → 502, bad target → 400).
  Then either chain to the configured upstream proxy or dial a pinned
  address.
- **Anything else** — `forward::handle`, which accepts only absolute-form
  `GET`/`HEAD` over `http://` (405 / 400 otherwise) and runs the same guard.

Tasks spawned by one connection:

| Task | Spawned in | Trigger | Ends |
|------|------------|---------|------|
| CONNECT relay | `server.rs` `spawn_relay` | the client's HTTP upgrade resolves | either side closes (`copy_bidirectional` returns) |
| Upstream CONNECT driver | `upstream.rs` `tunnel` | after the HTTP/1 handshake with the upstream proxy | the upstream connection ends or errors (logged at debug) |
| Plain-HTTP upstream driver | `upstream.rs` `forward` | after the handshake | same |
| Direct origin driver | `forward.rs` `forward_direct` | after the handshake with the pinned origin address | same |

Notes on the tunnel path:

- `connect_pinned` tries the resolver's addresses in order, each attempt
  bounded by `CONNECT_TIMEOUT` (5 s). The name is never resolved again.
- `upstream::tunnel` bounds both the TCP connect and the CONNECT handshake by
  `UPSTREAM_TIMEOUT` (5 s); a non-2xx answer from the upstream proxy becomes a
  502 to the client.
- The relay logs byte counts at debug when it closes cleanly and the error when
  `copy_bidirectional` fails. There is no timeout on an established tunnel:
  it lives until a side closes.

Failure behaviour for the whole proxy is fail-closed: a refusal is a plain-text
response with `Connection: close`, and the process never retries a refused
target on its own.

## Telemetry client

File: `crates/telemetry/src/init.rs` `TelemetryConfig::init`.

- Only built when `TELEMETRY__SENTRY_DSN` is set, non-blank and parses as a DSN. Otherwise
  only the fmt subscriber is installed and no Sentry client exists. A DSN that does not
  parse logs a warning and falls back to the same fmt-only setup.
- `sentry::init` creates the client with the release, environment, traces sample rate and the
  `scrub_event` / `scrub_log` hooks. The SDK runs its own transport and log batching on
  background threads it creates; the repository sets neither their queue sizes nor their
  timing.
- The `SpanLayer`, `LogLayer` and `ErrorLayer` (`ERROR` only) join the subscriber registry.
- Stopping: dropping `TelemetryGuard` closes the Sentry client. The guard lives in `main`,
  so this runs after the HTTP server has drained.

The browser equivalent is in `web/packages/shared/src/telemetry/browser.ts`: `Sentry.init`
(`@sentry/vue`) runs after the first render, only when telemetry is enabled and
`GET /api/telemetry` returns a DSN. The browser sends to its own Sentry project directly,
not through the backend. Nothing in the repository flushes on page unload.