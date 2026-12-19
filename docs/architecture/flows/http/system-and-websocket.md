# System routes, documents, browser telemetry config, and the WebSocket upgrade

`GET /api/health`, `GET /api/ready`, `GET /api/openapi.yaml`, `GET /api/asyncapi.yaml`,
`GET /api/ws`, `GET /api/telemetry`, the SPA catch-all, and
the `/api` 404 fallback.

---

## GET /api/health

Liveness. It answers `200` when the process is up and Valkey answers a ping, `503`
otherwise; the body is the same JSON in both cases (the path is exempt from the problem
normalizer, so a `503` keeps its JSON body).

- **Auth**: anonymous. **Rate limit**: none.
- **Response body** (`HealthResponse`, `crates/schema/src/http/system.rs`):
  - `ok`: boolean, true when Valkey answered;
  - `valkey`: `"up"` or `"down"`;
  - `draining`: the hub's shutdown flag;
  - `ytDlp.metrics` (`YtDlpMetrics`, camelCase): `videoFetched`, `videoFetchFailed`,
    `formatsSelected`, `postprocessStarted`, `postprocessCompleted`, `postprocessFailed`;
  - `ytDlp.statistics`: the yt-dlp crate's own `GlobalSnapshot` serde JSON
    (`downloads`, `fetches`, `post_processing`, `playlists`, `active_count`,
    `active_downloads`, `recent_downloads`; `Duration` as `{secs, nanos}`), or
    `null` when no handle is attached. The shape belongs to the crate, so the
    schema documents it as a free-form object;
  - `rateLimit.limits.{proxy_ip, proxy_token, media::check, playlist_preview}.rejected` —
    the 429 counters; all four keys are always present.
- Handler chain: `crates/api/src/routes/transport/health.rs:health` over `HealthState::live(store, hub,
  ytdlp)` with `.with_rate_metrics(rate_metrics)` (`crates/api/src/app.rs`):
  `ping_valkey` → `Store::is_healthy` (Valkey ping through the throttle repo handle);
  `is_draining` → `RoomHub::is_draining` (the watch channel);
  `ytdlp_metrics` → `YtDlp::metrics`; `ytdlp_statistics` → `YtDlp::statistics_json()` (the crate snapshot as its own serde JSON);
  `rate_limit` → `RateLimitMetrics::snapshot`.
- Store: one Valkey ping. No fan-out, no background work.
- Consumers: container/load-balancer probes. The web app does not call it.

## GET /api/ready

Readiness.

- **Auth**: anonymous. **Rate limit**: none.
- **Response body** (`ReadyResponse`): `{ok, ready, draining, valkey}`; `ready = !draining &&
  valkey_up` and `ok` repeats it. `200` when ready, `503` while draining or when Valkey is
  down. Same exemption from the problem normalizer.
- Chain: `crates/api/src/routes/transport/health.rs:ready` over the same `HealthState`.
- The drain flag is set by `RoomHub::drain` from the shutdown path in `src/main.rs`, which
  also closes every socket.

```mermaid
sequenceDiagram
  autonumber
  participant P as Probe
  participant A as API health or ready
  participant V as Valkey
  participant H as Hub
  P->>A: GET /api/health
  A->>V: ping
  A->>H: is_draining
  A->>A: yt-dlp metrics and rate counters
  A-->>P: 200 or 503 JSON body
```

---

## GET /api/openapi.yaml, GET /api/asyncapi.yaml

Serve the committed documents.

- **Auth**: anonymous. **Rate limit**: none. **Content-Type**: `application/yaml`.
- The bodies are `include_str!` constants in `src/openapi.rs`; the files are generated at
  build time by oas-forge from the `@openapi` / `@scope http` doc comments next to the
  handlers (`build.rs` writes `src/docs/openapi.yaml`). `asyncapi.yaml` carries the
  WebSocket channel `api_ws` (`/api/ws`).
- Chain: `src/openapi.rs:openapi_yaml` / `asyncapi_yaml`, mounted in the `/api` nest by
  `build_api_router` (`docs` argument from `src/main.rs`).
- Web: `web/app/pages/DocsScalarRest.vue` and `DocsRedocRest.vue` load `/api/openapi.yaml`;
  `DocsScalarWs.vue` and `DocsRedocWs.vue` load `/api/asyncapi.yaml`. Routes are registered in
  `web/app/router/index.ts`.

---

## GET /api/ws

The room WebSocket upgrade. The message protocol is documented in `src/docs/asyncapi.yaml`
(one channel, `api_ws`), not in the OpenAPI document.

- **Auth**: none at upgrade time. The route runs the session layer, so a `bakawatch_session`
  cookie is read when present and resolved to an account on every `room:join`
  (`SessionAccounts`); without a session the socket may still join as an anonymous identity,
  and `AUTH__ALLOW_ANONYMOUS` decides whether anonymous callers may create rooms (`POST /api/rooms`; a join never creates).
- **Rate limits**: no HTTP layer. Per-message quotas apply inside the socket, keyed
  `(room, user)` (`crates/ratelimit/src/room.rs`): `playback:play`/`pause` 20 cells refilled
  every 250 ms; `playback:seek` 600 cells at 1 per 10 ms; `seek:preview` 480 cells at 1 per
  50 ms; `participant:update` 30 cells at 1 per 500 ms; `cursor:point` 60 cells at 1 per
  50 ms; `playlist:preview` 30 cells at 1 per 2 s. The dispatch router checks the bucket before the
  handler and answers a denied message with `room:error` whose payload is
  `{code: "rate_limited", retryAfterMs}` (`crates/realtime/src/dispatch/router/checks.rs`).
- **Responses**: `101 Switching Protocols`; `503` (bare status) while the server is draining.
- Chain: `crates/ws/src/lib.rs:router` (`route("/api/ws", get(upgrade_handler))`) →
  `crates/ws/src/transport/mod.rs:ws_handler` (drain check, `WebSocketUpgrade::on_upgrade`) →
  `transport/socket.rs:handle_socket`.

Per-socket behaviour (`handle_socket`):

- one writer task drains a bounded outbound queue of `OUTBOUND_QUEUE_CAP` = 64 frames; a slow
  peer fills it and is closed with `1013` (try again later) instead of blocking the server;
- the forwarder multiplexes inbound frames, heartbeat ticks, room-scoped fan-out events, and
  the shutdown signal;
- the server pings every 20 s; a missing pong for 30 s closes with `1001`; a draining server
  closes with `1012`; the closing handshake gets 2 s before the socket is dropped;
- `requestId` dedupe remembers 256 ids per socket;
- fan-out delivery is filtered by `FanoutEvent::delivers_to` (room membership and optional
  target user); the event carries a typed `ServerMessage`, which the transport serialises with
  `into_text()`.

WS fan-out sources relevant to the HTTP routes: `room:snapshot`, `room:admission:changed`,
`room:renamed`, `room:deleted`, `room:kicked`, `session:capabilities`, `presence:batch`
(see the individual HTTP flow files), and `local-media:read` from the range route.

Invalidate/close behaviour: `room:deleted` closes the member sockets; a queue overflow closes
with `1013`; drain closes with `1012`. On exit `close_socket`
(`crates/ws/src/transport/close.rs`) drops the socket's memberships with
`registry.leave_all(sock.id)`, and empty rooms get `empty_since` stamped through
`RoomHub::note_rooms_quiet`.

Web: `web/app/realtime/ws.ts` (channel path `/api/ws`, generated client at
`web/app/realtime/generated/client.ts`, `CHANNEL_PATH = "/api/ws"`), used by
`useRoomConnection`, `usePlaylist`, `useRoomSecurity`, `usePresenceReporter`, the player
sync composables, and `useLocalShare`.

```mermaid
sequenceDiagram
  autonumber
  participant B as Browser
  participant A as Server
  participant H as RoomHub
  B->>A: GET /api/ws with Upgrade
  A->>A: session layer loads cookie
  alt draining
    A-->>B: 503
  else accepting
    A-->>B: 101 Switching Protocols
    B->>A: room:join
    A->>H: join flow
    H-->>B: room:snapshot session:capabilities room:control
  end
```

---

## GET /api/telemetry

Browser telemetry config. The page calls it once, after its first render, and starts its
Sentry client only when `dsn` is not `null`. A failed request is treated as telemetry off.

- **Auth**: anonymous. **Rate limit**: none. The route sits in the open part of the `/api`
  nest, so no session layer applies; `GET` is not one of the methods the origin guard checks.
- **Response body** (`TelemetryResponse`, `crates/schema/src/http/system.rs`, camelCase):
  - `dsn`: the public DSN of the browser Sentry project (`TELEMETRY__BROWSER_SENTRY_DSN`),
    `null` when unset or blank;
  - `environment`: `TELEMETRY__ENVIRONMENT`, default `production`;
  - `release`: `BAKAWATCH_GIT_SHA` from the environment, `null` when unset, empty or `unknown`;
  - `tracesSampleRate`: `TELEMETRY__TRACES_SAMPLE_RATE` clamped to `0..=1`;
  - `replaysSessionSampleRate`: `TELEMETRY__REPLAYS_SESSION_SAMPLE_RATE` (default `0.1`) clamped to `0..=1`;
  - `replaysOnErrorSampleRate`: `TELEMETRY__REPLAYS_ON_ERROR_SAMPLE_RATE` (default `1.0`) clamped to `0..=1`.
- Handler: `crates/api/src/routes/transport/telemetry.rs:telemetry`, reading the `TelemetryArgs`
  state that `build_api_router` sets from `ApiConfig::telemetry`.
- Store: none. Always `200`; "telemetry off" is an answer (`dsn: null`), not an error.
- Consumer: `web/packages/api/src/http/telemetry.ts` (`fetchTelemetryConfig`), called from
  `web/packages/app/src/main.ts`. The backend never proxies browser telemetry; the browser
  sends to Sentry directly with this DSN.

---

## SPA catch-all

`bakawatch::web::spa_router()` (`src/web.rs`) is merged last. Release builds serve the
embedded `web/dist` bundle (`rust_embed`, `WebDist`) with `index.html` as the 200 fallback;
each compressible asset is served from its `<path>.gz` sibling when the client's
`Accept-Encoding` includes gzip. Debug builds reverse-proxy to `WEB_DEV_URL` (default
`http://127.0.0.1:5173`). The configuration lists `/api/` as the API prefix, so `/api/*`
requests never reach the SPA.

- **Auth**: none. **Rate limit**: none. No store access, no fan-out.

## The `/api` 404 fallback

`crates/api/src/app.rs:api_not_found` answers `404` with `problem_for_status(NOT_FOUND)`:
`application/problem+json`, `type: bakawatch:problem:not_found`, `error: "not_found"`. It
covers unknown `/api/*` paths and, in a build without yt-dlp, `/api/media/check`.
