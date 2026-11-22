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
    wire["bakasync-wire"]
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
    api --> wire
    api --> ws
    auth --> domain
    auth --> store
    media --> domain
    media --> store
    media --> wire
    realtime --> domain
    realtime --> media
    realtime --> ratelimit
    realtime --> store
    realtime --> wire
    store --> domain
    store --> wire
    telemetry --> domain
    wire --> domain
    ws --> domain
    ws --> ratelimit
    ws --> realtime
    ws --> telemetry
    ws --> wire
    root -. dev .-> api
    root -. dev .-> auth
    root -. dev .-> domain
    root -. dev .-> media
    root -. dev .-> realtime
    root -. dev .-> store
    root -. dev .-> wire
    root -. dev .-> ws
    api -. dev .-> auth
    api -. dev .-> store
    media -. dev .-> store
    realtime -. dev .-> store
    ws -. dev .-> realtime
    ws -. dev .-> store
```

## Layers

- **Leaf:** `bakasync-config`, `bakasync-domain`, `bakasync-ratelimit`
  (no bakasync dependencies).
- **Vocabulary:** `bakasync-wire` (on domain), `bakasync-telemetry` (on domain).
- **Storage:** `bakasync-store` (on domain, wire). It owns every Valkey and
  SQL operation: the outer `Store` holds one repo struct per repository
  (`accounts`, `identities`, `rooms`, `live`, `media`, `tokens`, `leases`,
  `throttles`, `audit`, `admin`, `sessions`), and the repo traits are
  implemented on those structs, never on the inner handles.
- **Services:** `bakasync-media` (on domain, store, wire) and
  `bakasync-auth` (on domain, store) keep their policy and program against
  the store seams.
- **Engine:** `bakasync-realtime` (on domain, media, ratelimit, store, wire).
  It owns rooms, playlists, deletion, settings, roles, and the socket hub.
- **Transport:** `bakasync-ws` (on realtime, wire, domain, ratelimit,
  telemetry). The WebSocket upgrade, the socket loop, and the message schema.
- **HTTP:** `bakasync-api` (on everything above). Route handlers decode the
  request, call the owning crate, and map the result to a response.
- **Binary:** the root package connects the store, builds the yt-dlp handle,
  and wires the API, the config and the background tasks together. The
  former `bakasync-backends` crate is gone: its startup work lives in `main`.

## Notes

- `bakasync-store` is the only crate that talks to Valkey or SQL. Its repos
  take the inner handles at construction, so both backends are required and a
  missing one fails startup.
- The store depends on `bakasync-wire` for the media record types
  (`LocalMediaMeta`, `AbrInfo`); `wire` depends only on `domain`, so this adds
  no cycle.
- `bakasync-ws` does not depend on the store. It receives the engine hub
  (`RoomHub`, built over the store) and resolves accounts through the
  `AccountResolver` the api installs.
- `bakasync-realtime` reads the room record through the store, which merges
  the SQL row (durable half: ownership, settings, playlist, roles) with the
  live `room:{id}:state` key (playback, presence, action log).
- Written from the `bakasync-*` entries in each `Cargo.toml` (`cargo metadata
  --no-deps`); update the diagram when a `[dependencies]` or
  `[dev-dependencies]` table changes.
