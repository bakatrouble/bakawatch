# Crate dependencies

Workspace crates and their `bakawatch-*` dependencies, read from each
`Cargo.toml`. Solid arrows are normal dependencies. Dotted arrows are
dev-dependencies only. The binary (`bakawatch`, the root package) sits on top.

```mermaid
flowchart TD
    root["bakawatch"]
    api["bakawatch-api"]
    auth["bakawatch-auth"]
    config["bakawatch-config"]
    media["bakawatch-media"]
    ratelimit["bakawatch-ratelimit"]
    realtime["bakawatch-realtime"]
    schema["bakawatch-schema"]
    store["bakawatch-store"]
    telemetry["bakawatch-telemetry"]
    ws["bakawatch-ws"]
    root --> store
    root --> media
    root --> ws
    root --> realtime
    root --> api
    root --> auth
    root --> telemetry
    root --> config
    root --> ratelimit
    api --> auth
    api --> config
    api --> media
    api --> ratelimit
    api --> realtime
    api --> schema
    api --> store
    api --> telemetry
    api --> ws
    auth --> schema
    auth --> store
    auth --> telemetry
    media --> schema
    media --> store
    media --> telemetry
    ratelimit --> schema
    realtime --> media
    realtime --> ratelimit
    realtime --> schema
    realtime --> store
    realtime --> telemetry
    store --> schema
    store --> telemetry
    ws --> ratelimit
    ws --> realtime
    ws --> schema
    ws --> telemetry
    root -. dev .-> schema
    ws -. dev .-> store
```

## Layers

- **Leaf:** `bakawatch-config`, `bakawatch-ratelimit`, `bakawatch-schema`,
  `bakawatch-telemetry` (no bakawatch dependencies).
- **Schema:** `bakawatch-schema` holds every shape the server and clients
  share, in four modules: `ws` (WebSocket protocol envelopes), `shared`
  (payloads both the WebSocket and HTTP layers use, and the fan-out
  channel), `room` (the room record and its value types: roles, playlist,
  playback, participants, presence, the action log, the join-password
  record, and the pure split into durable and ephemeral halves), and `http`
  (request and response DTOs). Pure serde with no transport.
- **Storage:** `bakawatch-store` (on schema, telemetry). It owns every Valkey
  and SQL operation: the outer `Store` holds one repo struct per repository
  (`accounts`, `identities`, `rooms`, `live`, `media`, `tokens`, `leases`,
  `throttles`, `audit`, `admin`, `sessions`), the repo traits and row types
  live next to their impls, and they are implemented on those structs, never
  on the inner handles. It also holds the room slug rules (`slugs`) and the
  room-state publish payload (`publish`).
- **Services:** `bakawatch-media` (on store, telemetry, schema) and
  `bakawatch-auth` (on schema, store, telemetry) keep their policy and
  program against the store seams.
- **Engine:** `bakawatch-realtime` (on media, ratelimit, store, telemetry,
  schema). It owns rooms, playlists, deletion, settings, roles, the socket
  hub, and the room rules (`room`: state changes, ownership transfer, the
  action-log writers, security, display names).
- **Transport:** `bakawatch-ws` (on realtime, schema, ratelimit, telemetry).
  The WebSocket upgrade and the socket loop.
- **HTTP:** `bakawatch-api` (on everything above). Route handlers decode the
  request, call the owning crate, and map the result to a response.
- **Binary:** the root package connects the store, builds the yt-dlp handle,
  and wires the API, the config and the background tasks together.

## Notes

- `bakawatch-store` is the only crate that talks to Valkey or SQL. Its repos
  take the inner handles at construction, so both backends are required and a
  missing one fails startup.
- The store depends on `bakawatch-schema` for the room record and the media
  record types; `schema` has no bakawatch dependency, so this adds no cycle.
- Account rows, OIDC seams, the extract-lock/resolve-lease seams, and the
  session-index TTL live in `bakawatch-store`; the OIDC find-or-create flow
  lives with them because it only orchestrates the claim seams. The proxy
  token types and the `TokenStore` port live in `bakawatch-store`. `redact` lives in `bakawatch-telemetry`. The SSRF guard,
  the thumbnail keys, the resolved-media model, the mint functions, and the
  production DNS resolver live in `bakawatch-media`.
- `bakawatch-ws` does not depend on the store. It receives the engine hub
  (`RoomHub`, built over the store) and resolves accounts through the
  `AccountResolver` the api installs.
- `bakawatch-realtime` reads the room record through the store, which merges
  the SQL row (durable half: ownership, settings, playlist, roles) with the
  live `room:{id}:state` key (playback, presence, action log).
- Written from the `bakawatch-*` entries in each `Cargo.toml` (`cargo metadata
  --no-deps`); update the diagram when a `[dependencies]` or
  `[dev-dependencies]` table changes.
