# Crate dependencies

Workspace crates and their `bakawatch-*` dependencies, read from each
`Cargo.toml`. Solid arrows are normal dependencies. Dotted arrows are
dev-dependencies only. The binary (`bakawatch`, the root package) sits on top.

```mermaid
flowchart TD
    root["bakawatch"]
    api["bakawatch-api"]
    auth["bakawatch-auth"]
    egress["bakawatch-egress"]
    media["bakawatch-media"]
    ratelimit["bakawatch-ratelimit"]
    realtime["bakawatch-realtime"]
    schema["bakawatch-schema"]
    store["bakawatch-store"]
    telemetry["bakawatch-telemetry"]
    ws["bakawatch-ws"]
    root --> api
    root --> auth
    root --> egress
    root --> media
    root --> ratelimit
    root --> realtime
    root --> store
    root --> telemetry
    root --> ws
    api --> auth
    api --> egress
    api --> media
    api --> ratelimit
    api --> realtime
    api --> schema
    api --> store
    api --> telemetry
    auth --> schema
    auth --> store
    auth --> telemetry
    media --> egress
    media --> schema
    media --> store
    media --> telemetry
    ratelimit --> schema
    realtime --> egress
    realtime --> media
    realtime --> ratelimit
    realtime --> schema
    realtime --> store
    realtime --> telemetry
    store --> schema
    store --> telemetry
    ws --> auth
    ws --> ratelimit
    ws --> realtime
    ws --> schema
    ws --> telemetry
    root -. dev .-> api
    root -. dev .-> auth
    root -. dev .-> media
    root -. dev .-> realtime
    root -. dev .-> schema
    root -. dev .-> store
    root -. dev .-> ws
    api -. dev .-> auth
    api -. dev .-> store
    media -. dev .-> store
    realtime -. dev .-> store
    ws -. dev .-> realtime
    ws -. dev .-> store
```

## Layers

- **Leaf:** `bakawatch-schema`, `bakawatch-telemetry` (no bakawatch
  dependencies).
- **Egress:** `bakawatch-egress` (no bakawatch dependencies) owns the SSRF
  guard (`guard`, `dns`), the CONNECT target policy (`target`), and the
  in-process HTTP CONNECT proxy (`proxy`, `config`, `endpoint`). Media, the
  API, and the engine depend on it; it depends on none of them.
- **Schema:** `bakawatch-schema` holds every shape the server and clients
  share, in four modules: `ws` (WebSocket protocol envelopes), `shared`
  (payloads both the WebSocket and HTTP layers use, and the `FanoutEvent`
  envelope the fan-out carries), `room` (the room record and its value
  types: roles, playlist, playback, participants, presence, the action log,
  the join-password record, and the pure split into durable and ephemeral
  halves), and `http` (request and response DTOs). Pure serde with no
  transport.
- **Rate limits:** `bakawatch-ratelimit` (on schema) holds the limiter
  policy and the WS rate limits (`room` module).
- **Storage:** `bakawatch-store` (on schema, telemetry). It owns every Valkey
  and SQL operation: the outer `Store` holds one repo struct per repository
  (`accounts`, `identities`, `rooms`, `live`, `media`, `tokens`, `leases`,
  `throttles`, `audit`, `admin`, `sessions`), the repo traits and row types
  live next to their impls, and they are implemented on those structs, never
  on the inner handles. Each repo module also holds its area's record types
  and pure helpers, e.g. the room slug rules (`repos::rooms`) and the
  room-state publish payload (`repos::live::publish`).
- **Services:** `bakawatch-media` (on store, telemetry, schema, egress) and
  `bakawatch-auth` (on schema, store, telemetry) keep their policy and
  program against the store seams. `auth` also owns the session-to-account
  resolver (`session::accounts`: `AccountResolver`, `AccountSession`,
  `SessionAccounts`) that the socket asks on every `room:join`.
- **Engine:** `bakawatch-realtime` (on media, ratelimit, store, telemetry,
  schema). Its modules: `room` (the room rules: state changes, ownership
  transfer, the action-log writers, security, display names; the state
  mutations `playback`, `presence`, `settings`, `store`, `gate`,
  `participant_role`; and `lifecycle` for admission, slugs, deletion, and the
  sweep), `playlist` (commands, advance, import, preview, local files, and
  the REST pipeline in `playlist::rest`), `resolve` (the background resolve
  jobs: live, first play, mint, duration, thumbnail, stale refresh, reclaim),
  `hub` (the socket hub `RoomHub` and the in-process fan-out channel
  `hub::fanout`: `Fanout`, `FANOUT_CAPACITY`), `dispatch` (`room:join` and the
  WS dispatch router), `identity` (anonymous identity and argon2 hashing), and
  `listing` (the admin and account room listings).
- **Transport:** `bakawatch-ws` (on auth, realtime, ratelimit, schema,
  telemetry). The WebSocket upgrade (`ws_handler`, the `/api/ws` router),
  the socket loop, and the per-socket state (`WsState`: the hub, the socket
  config, the account resolver).
- **HTTP:** `bakawatch-api` (on auth, media, ratelimit, realtime, schema,
  store, telemetry). Route handlers decode the request, call the
  owning crate, and map the result to a response. `app::surface` wraps the
  `/api` routes in the origin guard and the problem normalizer.
- **Binary:** the root package owns the clap flags (`config::ServeFlags`) and
  the layered loader (`config`: TOML file < `.env` file < environment < flags,
  built with `rune-config`) that fills the typed `ServeArgs` each crate's
  settings struct comes from; the cross-field rules live there. It connects the
  store, builds the yt-dlp handle and the engine
  hub, builds the `WsState` with the account resolver, mounts the WS route
  beside the API, applies `api::app::surface`, and merges the OTLP proxy and
  the SPA. It also starts the background tasks.

## Notes

- `bakawatch-store` is the only crate that talks to Valkey or SQL. Its repos
  take the inner handles at construction, so both backends are required and a
  missing one fails startup.
- The store depends on `bakawatch-schema` for the room record and the media
  record types; `schema` has no bakawatch dependency, so this adds no cycle.
- Account rows, OIDC seams, the extract-lock/resolve-lease seams, and the
  session-index TTL live in `bakawatch-store`; the OIDC find-or-create flow
  lives with them because it only orchestrates the claim seams. The proxy
  token types and the `TokenStore` port live in `bakawatch-store`. `redact`
  lives in `bakawatch-telemetry`. The SSRF guard, the production DNS
  resolver, and the in-process egress proxy live in `bakawatch-egress`; the
  thumbnail keys, the resolved-media model, and the mint functions live in
  `bakawatch-media`.
- `bakawatch-ws` does not depend on the store or on the api. It receives the
  engine hub (`RoomHub`, built over the store) and asks `bakawatch-auth` for
  accounts through `AccountResolver`; the binary installs `SessionAccounts`.
- `bakawatch-api` does not depend on `bakawatch-ws`. The binary mounts the WS
  route next to the `/api` nest. `api::app::surface` applies the origin guard
  and the problem normalizer to both, so the origin check covers the socket
  upgrade.
- `bakawatch-realtime` reads the room record through the store, which merges
  the SQL row (durable half: ownership, settings, playlist, roles) with the
  live `room:{id}:state` key (playback, presence, action log).
- `bakawatch-media` does not depend on realtime. Its local-file serve takes a
  `broadcast::Sender<FanoutEvent>` (from `Fanout::sender()`), so the fan-out
  channel can live in realtime without a cycle.
- Written from the `bakawatch-*` entries in each `Cargo.toml` (`cargo metadata
  --no-deps`); update the diagram when a `[dependencies]` or
  `[dev-dependencies]` table changes.
