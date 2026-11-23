# Crate dependencies

Workspace crates and their `bakasync-*` dependencies, read from each
`Cargo.toml`. Solid arrows are normal dependencies. Dotted arrows are
dev-dependencies only. The binary (`bakasync`, the root package) sits on top.

```mermaid
flowchart TD
    root["bakasync"]
    api["bakasync-api"]
    auth["bakasync-auth"]
    config["bakasync-config"]
    domain["bakasync-domain"]
    media["bakasync-media"]
    ratelimit["bakasync-ratelimit"]
    realtime["bakasync-realtime"]
    store["bakasync-store"]
    telemetry["bakasync-telemetry"]
    schema["bakasync-schema"]
    ws["bakasync-ws"]
    root --> api
    root --> auth
    root --> config
    root --> domain
    root --> media
    root --> ratelimit
    root --> realtime
    root --> store
    root --> telemetry
    root --> ws
    api --> auth
    api --> config
    api --> domain
    api --> media
    api --> ratelimit
    api --> realtime
    api --> store
    api --> telemetry
    api --> schema
    api --> ws
    auth --> domain
    auth --> store
    auth --> telemetry
    media --> store
    media --> telemetry
    media --> schema
    realtime --> domain
    realtime --> media
    realtime --> ratelimit
    realtime --> store
    realtime --> telemetry
    realtime --> schema
    store --> domain
    store --> telemetry
    store --> schema
    domain --> schema
    ws --> domain
    ws --> ratelimit
    ws --> realtime
    ws --> telemetry
    ws --> schema
    root -. dev .-> api
    root -. dev .-> auth
    root -. dev .-> domain
    root -. dev .-> media
    root -. dev .-> realtime
    root -. dev .-> store
    root -. dev .-> schema
    root -. dev .-> ws
    api -. dev .-> auth
    api -. dev .-> store
    media -. dev .-> store
    realtime -. dev .-> store
    ws -. dev .-> realtime
    ws -. dev .-> store
```

## Layers

- **Leaf:** `bakasync-config`, `bakasync-ratelimit`, `bakasync-schema`,
  `bakasync-telemetry` (no bakasync dependencies).
- **Vocabulary:** `bakasync-schema` (no bakasync dependencies). `bakasync-telemetry` is the
  alert/log vocabulary and stays a leaf so every crate can redact without
  pulling the domain in.
- **Domain:** `bakasync-domain` (on schema) holds the room rules (`state`,
  `state_split`, `actionlog`, `ownership`, `room_security`,
  `room_display_name`, `caller`, `slugs`). The room record and its value types
  live in `bakasync-schema::room`. It sits below store. The SSRF guard and thumbnail keys live in
  `bakasync-media`; the proxy token types and store live in
  `bakasync-store`.
- **Storage:** `bakasync-store` (on domain, telemetry, schema). It owns every
  Valkey and SQL operation: the outer `Store` holds one repo struct per
  repository (`accounts`, `identities`, `rooms`, `live`, `media`, `tokens`,
  `leases`, `throttles`, `audit`, `admin`, `sessions`), the repo traits and
  row types live next to their impls, and they are implemented on those
  structs, never on the inner handles.
- **Services:** `bakasync-media` (on store, telemetry, schema) and
  `bakasync-auth` (on domain, store, telemetry) keep their policy and
  program against the store seams.
- **Engine:** `bakasync-realtime` (on domain, media, ratelimit, store,
  telemetry, schema). It owns rooms, playlists, deletion, settings, roles, and
  the socket hub.
- **Schema:** `bakasync-schema` holds every message and DTO shape the server
  and clients share, in three modules: `ws` (the WebSocket protocol
  envelopes), `shared` (payloads both the WebSocket and HTTP layers use, and
  the fan-out channel), and `http` (request and response DTOs). Pure serde
  with no transport.
- **Transport:** `bakasync-ws` (on realtime, schema, domain, ratelimit,
  telemetry). The WebSocket upgrade and the socket loop.
- **HTTP:** `bakasync-api` (on everything above). Route handlers decode the
  request, call the owning crate, and map the result to a response.
- **Binary:** the root package connects the store, builds the yt-dlp handle,
  and wires the API, the config and the background tasks together. The
  former `bakasync-backends` crate is gone: its startup work lives in `main`.

## Notes

- `bakasync-store` is the only crate that talks to Valkey or SQL. Its repos
  take the inner handles at construction, so both backends are required and a
  missing one fails startup.
- The store depends on `bakasync-schema` for the media record types
  (`LocalMediaMeta`, `AbrInfo`); `schema` has no bakasync dependency, so this adds
  no cycle.
- Account rows, OIDC seams, the extract-lock/resolve-lease seams, and the
  session-index TTL live in `bakasync-store`; the OIDC find-or-create flow
  lives with them because it only orchestrates the claim seams. The proxy
  token types, the `TokenStore` port, and the session-index TTL live in
  `bakasync-store`. `redact` lives in `bakasync-telemetry`. The SSRF guard,
  the thumbnail keys, the resolved-media model, the mint functions, and the
  production DNS resolver live in `bakasync-media`.
- `bakasync-ws` does not depend on the store. It receives the engine hub
  (`RoomHub`, built over the store) and resolves accounts through the
  `AccountResolver` the api installs.
- `bakasync-realtime` reads the room record through the store, which merges
  the SQL row (durable half: ownership, settings, playlist, roles) with the
  live `room:{id}:state` key (playback, presence, action log).
- Written from the `bakasync-*` entries in each `Cargo.toml` (`cargo metadata
  --no-deps`); update the diagram when a `[dependencies]` or
  `[dev-dependencies]` table changes.
