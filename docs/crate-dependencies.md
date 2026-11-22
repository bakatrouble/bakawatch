# Crate dependencies

Workspace crates and their `bakasync-*` dependencies, read from each
`Cargo.toml`. Solid arrows are normal dependencies. Dotted arrows are
dev-dependencies only. The binary (`bakasync`, the root package) sits on top.

```mermaid
flowchart TD
    root["bakasync"]
    api["bakasync-api"]
    auth["bakasync-auth"]
    backends["bakasync-backends"]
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
    root --> backends
    root --> config
    root --> domain
    root --> media
    root --> ratelimit
    root --> realtime
    root --> store
    root --> telemetry
    root --> ws
    api --> auth
    api --> backends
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
    backends --> config
    backends --> media
    backends --> store
    media --> domain
    media --> store
    media --> wire
    realtime --> domain
    realtime --> media
    realtime --> ratelimit
    realtime --> store
    realtime --> wire
    store --> domain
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
```

## Layers

- **Leaf:** `bakasync-config`, `bakasync-domain`, `bakasync-ratelimit`
  (no bakasync dependencies).
- **Vocabulary:** `bakasync-wire` (on domain), `bakasync-telemetry` (on domain).
- **Storage and services:** `bakasync-store` (on domain), `bakasync-media`
  (on domain, store, wire), `bakasync-auth` (on domain, store).
- **Composition of backends:** `bakasync-backends` (on config, media, store).
- **Engine:** `bakasync-realtime` (on domain, media, ratelimit, store, wire).
  It owns rooms, playlists, deletion, settings, roles, and the socket hub.
- **Transport:** `bakasync-ws` (on realtime, wire, domain, ratelimit,
  telemetry). The WebSocket upgrade, the socket loop, and the message schema.
- **HTTP:** `bakasync-api` (on everything above). Route handlers decode the
  request, call the owning crate, and map the result to a response.
- **Binary:** the root package wires the API, the config and the background
  tasks together.

## Notes

- `bakasync-config` is a leaf again. `bakasync-backends` builds the Valkey,
  SQL and yt-dlp handles from `ServeConfig`.
- `bakasync-ws` does not reach into auth, media, or store. Account resolution
  arrives through the `AccountResolver` the api installs.
- `bakasync-wire` holds the protocol types shared by the engine, the transport,
  and the HTTP edge, including the ABR rendition type.
- Written from the `bakasync-*` entries in each `Cargo.toml` (`cargo metadata
  --no-deps`); update the diagram when a `[dependencies]` or
  `[dev-dependencies]` table changes.
