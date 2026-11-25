# bakasync architecture

bakasync is a watch-together server. It is a Rust workspace (`crates/*` plus the root binary in `src/`) that serves a Vue 3 + TypeScript web app (`web/`), embedded in the binary. Rooms live in two stores. Durable state (accounts, room ownership, settings, playlist, roles) is in SQL. Ephemeral state (playback, presence, action log) is in Valkey. Clients talk to the server over REST for writes such as playlist edits and settings. They use one WebSocket per room for live state, playback control and presence.

Every page under this folder was written from the source code, file by file. Where the code and its comments or the published API documents disagree, the page states what the code does and records the disagreement. [findings.md](findings.md) collects these disagreements, and [unused-code.md](unused-code.md) lists the code nothing uses.

```mermaid
flowchart LR
  Browser["Browser (web/)"] -- "REST /api/*" --> Api[api]
  Browser -- "WS /api/ws" --> Ws[ws]
  Browser -- "media /api/proxy, /hls, local range" --> Media[media]
  Api --> Realtime[realtime]
  Ws --> Realtime
  Realtime --> Store[store]
  Media --> Store
  Store --> Valkey[("Valkey")]
  Store --> Sql[("SQL")]
  Media -- "yt-dlp, ffprobe, upstream HTTP" --> Egress[egress]
  Egress --> Internet(("upstreams"))
```

## Workspace crates

Edges are normal (non-dev) dependencies between workspace packages, taken from `cargo metadata`.

```mermaid
flowchart TD
  root["bakawatch (root binary)"] --> api & auth & egress & media & ratelimit & realtime & store & telemetry & ws
  api --> auth & egress & media & ratelimit & realtime & schema & store & telemetry
  ws --> auth & ratelimit & realtime & schema & telemetry
  realtime --> egress & media & ratelimit & schema & store & telemetry
  auth --> schema & store & telemetry
  media --> egress & schema & store & telemetry
  store --> schema & telemetry
  ratelimit --> schema
```

## Map

### Rust modules (every module, type and function)

| Crate | What it owns | Docs |
| --- | --- | --- |
| root (`src/`) | CLI, config loading, startup, router assembly, graceful shutdown, served OpenAPI/AsyncAPI docs, embedded SPA | [rust/root](rust/root/README.md) |
| api | HTTP transport: routes, session layer, problem responses, origin guard, rate-limit layers | [rust/api](rust/api/README.md) |
| ws | WebSocket transport: upgrade, reader/writer loop, heartbeat, close handshake, inbound decode, signalling | [rust/ws](rust/ws/README.md) |
| realtime | Engine: rooms, playback, playlist queue, presence, join, dispatch, hub, resolve queue, lifecycle sweep | [rust/realtime](rust/realtime/README.md) |
| store | Every Valkey and SQL operation behind repos; room record split and merge; Lua scripts | [rust/store](rust/store/README.md) |
| schema | Wire types: WS client/server messages, shared room types, HTTP DTOs | [rust/schema](rust/schema/README.md) |
| media | URL classification and resolve (YouTube, Jellyfin/Emby, direct, local), media proxy and HLS rewrite, yt-dlp, ffprobe, thumbnails | [rust/media](rust/media/README.md) |
| egress | Outbound network guard: DNS/IP filtering, allow lists, forward proxy | [rust/egress](rust/egress/README.md) |
| auth | Accounts, local password login, OIDC login and link, sessions, admin | [rust/auth](rust/auth/README.md) |
| ratelimit | HTTP and per-room rate limits, limiter metrics | [rust/ratelimit](rust/ratelimit/README.md) |
| telemetry | Tracing/OTLP setup, redaction, span and log helpers | [rust/telemetry](rust/telemetry/README.md) |

### Frontend (every file and function)

| Area | Docs |
| --- | --- |
| Player: `components/player/**` and `player/` (Video.js/HLS, YouTube iframe, skin, sync) | [web/player](web/player/README.md) |
| Other components and pages, `App.vue`, `main.ts` | [web/components](web/components/README.md) |
| Logic: composables, stores, realtime client, API wrappers, router, telemetry, utils | [web/logic](web/logic/README.md) |

### Workers

Every background task on the server and in the browser, with its trigger, algorithm, outgoing messages, side effects and how it stops: [workers](workers/README.md).

### Flows

| Flow set | Coverage | Docs |
| --- | --- | --- |
| WebSocket messages | All 24 client-to-server and 15 server-to-client message types, checked against `src/docs/asyncapi.yaml` | [flows/ws](flows/ws/README.md) |
| HTTP endpoints | All 44 mounted endpoints, checked against `src/docs/openapi.yaml` | [flows/http](flows/http/README.md) |
| User actions | About 70 UI actions traced from the click to every client's UI | [flows/user-actions](flows/user-actions/README.md) |

## Related documents

- [../crate-dependencies.md](../crate-dependencies.md)
- [../data-model.md](../data-model.md)
- [../configuration.md](../configuration.md)
- [../telemetry.md](../telemetry.md)
- [../buffering-wait.md](../buffering-wait.md)
