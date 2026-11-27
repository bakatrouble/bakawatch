# crates/realtime — room engine

Crate name `bakawatch-realtime`, lib target `bakawatch_realtime`, Rust edition 2024.
About 10.6k lines across 73 files under `crates/realtime/src`.

The crate is the room engine: admission and slugs, anonymous identity, the
persisted room record and its mutations, rooms over the socket transport
(join, hub, fan-out, per-room tickers), playlist reducers, the REST playlist
pipeline, and the background resolve jobs (first play, live resolve, mint,
duration, thumbnail, stale refresh, reclaim).

The crate never reads the environment. Configuration arrives as
`RealtimeArgs` (merged by the root crate) or as the engine-owned `WsConfig`.

## Scope and boundaries

- The socket transport lives in `crates/ws` and depends on this crate, never
  the reverse. `crates/api` calls the REST-facing entry points here.
- The persisted record and its value types (`RoomState`, `PlaylistItem`,
  `Participant`, `ActionLogEntry`, `Role`, ...) live in
  `crates/schema/src/room`. This crate mutates them through pure functions.
- Storage lives in `crates/store`: `store.live` (`LiveRoomsRepo`),
  `store.rooms` (`RoomsRepo`, SQL registry), `store.admin`, `store.media`,
  `store.audit`, `store.accounts`, `store.leases`.
- Media work (yt-dlp, resolver, mint, thumbnails, Jellyfin, local relay)
  lives in `crates/media`; SSRF/DNS guards live in `crates/egress`; WS rate
  buckets in `crates/ratelimit`; redaction in `crates/telemetry`.

## Module tree

```
bakawatch_realtime (lib.rs)
├── config                     RealtimeArgs, WsConfig
├── dispatch                   WS dispatch: join, router, S2C constructors
│   ├── join                   payload, caller resolution, join S2C events
│   ├── join_core              pure join decisions (password, role, participant)
│   ├── router/                message type → handler, rate bucket, role gate
│   │   └── checks             error events, code constants
│   ├── s2c                    admission/renamed/kicked/deleted events, presence entries
│   ├── snapshot               room:snapshot projection
│   └── store_join             store-backed room:join flow
├── hub                        engine state shared by socket tasks
│   ├── backend                RoomBackend: load/update rooms
│   ├── changes                publish_room_changed
│   ├── departure              participant departure fan-out
│   ├── fanout                 in-process broadcast wrapper
│   ├── local_media            local-file chunks, ready, viewer tokens
│   ├── playlist               playlist command entry + resolve job queue glue
│   ├── preview                playlist:preview on the hub
│   ├── room_cache             per-room state cache fed by pub/sub
│   ├── rooms                  RoomRegistry (socket membership, ticker claims)
│   └── ticker                 per-room 250 ms ticker
├── identity                   anonymous userId+userSecret, argon2id
│   └── argon                  spawn_blocking wrappers, join passwords
├── listing                    room listings
│   ├── admin::rooms            admin table page
│   └── owned_rooms            account room cards
├── playlist                   playlist ops
│   ├── advance                playlist:advance (skip / ended)
│   ├── cmd                    pure reducers, PlaylistCtx, error codes
│   ├── import                 preview import (per-entry outcomes)
│   ├── local                  local-file add + ready flip
│   ├── player_writeback       item error / duration / title
│   ├── preview                playlist:preview (yt-dlp), stored record
│   ├── preview_jellyfin       Jellyfin series/season enumeration + thumbs
│   └── rest/                  REST pipeline
│       ├── auth               PlaylistAccess authorization
│       ├── mutation           mutate / import_preview drivers
│       └── persist            update_and_fanout, finish_resolve, preview load
├── resolve                    background resolve jobs
│   ├── duration               ffprobe duration write-back
│   ├── first_play             resolve-once with the resolve lease
│   ├── live                   resolver + playlist live entry points
│   ├── mint                   proxy-token mint for resolved items
│   ├── queue                  process-wide paced resolve queue
│   ├── reclaim                abandoned-lease re-run
│   ├── stale_refresh/         proof-of-stale upstream re-resolve
│   │   └── refresh            the hook implementation
│   └── thumbnail              ffmpeg thumbnail write-back
└── room                       room record rules
    ├── actionlog              action-log helpers (TransferReason moved to schema)
    ├── display_name           display name validation
    ├── gate                   role gate for WS message types
    ├── lifecycle/             create, delete, sweep
    │   ├── admission/         pure admission + store creation
    │   │   └── create         create_room
    │   ├── delete/            delete_room, dataset removal
    │   │   └── request        HTTP delete request driver
    │   ├── slugs              slug normalize / claim / release
    │   └── sweep              temporary-room sweeper
    ├── moderation             resolve_actor for REST moderation
    ├── ownership              transfer_ownership, prune successor
    ├── participant_kick       kick application
    ├── participant_role       role change application
    ├── playback/              play/pause/seek/rate
    │   ├── sponsor            SponsorBlock skip state machine
    │   └── wait               buffering wait state machine
    ├── presence/              presence, seek preview, preferences
    │   └── cursor             shared pointers
    ├── security               join passwords, default role, participant role
    ├── settings/              PATCH room settings
    │   ├── sponsor            SponsorBlock settings patch
    │   └── validate           authorize + validate + apply
    ├── state                  pure state helpers (now_ms, participants, log)
    └── store                  CAS update loop, pub/sub decoding
```

## Intra-crate dependencies

Derived from every `use crate::...` in the crate. Arrow labels are the number
of importing statements; self-edges (a module's own items) are omitted.

Top-level groups:

```mermaid
graph LR
  hub -->|14| dispatch
  hub -->|12| room
  hub -->|5| resolve
  hub -->|4| playlist
  hub -->|4| config
  resolve -->|9| playlist
  resolve -->|9| room
  resolve -->|7| config
  resolve -->|3| dispatch
  resolve -->|1| hub
  room -->|7| hub
  room -->|6| dispatch
  room -->|2| identity
  room -->|2| config
  playlist -->|6| room
  playlist -->|5| dispatch
  playlist -->|4| resolve
  playlist -->|2| config
  playlist -->|2| hub
  dispatch -->|5| room
  dispatch -->|2| identity
  dispatch -->|1| config
  identity -->|1| room
  listing -->|1| resolve
```

Key submodule edges (`A --> B` when `A` imports from `B`):

Room, dispatch and lifecycle:

```mermaid
graph TD
  join["dispatch::join"] --> admission["room::lifecycle::admission"]
  join_core["dispatch::join_core"] --> state["room::state"]
  router["dispatch::router"] --> gate["room::gate"]
  gate --> join
  store_join["dispatch::store_join"] --> admission
  store_join --> store["room::store"]
  store_join --> identity["identity"]
  store --> ownership["room::ownership"]
  actionlog["room::actionlog"] --> ownership
  actionlog --> state
  playback["room::playback"] --> actionlog
  wait["room::playback::wait"] --> actionlog
  sponsor["room::playback::sponsor"] --> actionlog
  admission --> slugs["room::lifecycle::slugs"]
  create["room::lifecycle::admission::create"] --> admission
  create --> slugs
  create --> state
  sweep["room::lifecycle::sweep"] --> del["room::lifecycle::delete"]
  sweep --> state
  del_req["room::lifecycle::delete::request"] --> hub["hub"]
  del_req --> s2c["dispatch::s2c"]
  kick["room::participant_kick"] --> moderation["room::moderation"]
  kick --> actionlog
  kick --> del
  kick --> s2c
  role["room::participant_role"] --> moderation
  role --> security["room::security"]
  role --> actionlog
  role --> del
  role --> join
  settings["room::settings"] --> s2c
  settings --> changes["hub::changes"]
  settings --> del
  settings --> validate["room::settings::validate"]
  validate --> display["room::display_name"]
  validate --> security
  validate --> state
  moderation --> identity
  identity_argon["identity::argon"] --> security
```

Playlist, resolve and hub:

```mermaid
graph TD
  cmd["playlist::cmd"] --> router["dispatch::router"]
  cmd --> gate["room::gate"]
  cmd --> actionlog["room::actionlog"]
  cmd --> thumb["resolve::thumbnail"]
  adv["playlist::advance"] --> cmd
  adv --> playback["room::playback"]
  prev["playlist::preview"] --> router
  prev --> cmd
  prev_jf["playlist::preview_jellyfin"] --> prev
  local["playlist::local"] --> cmd
  import["playlist::import"] --> cmd
  import --> prev
  import --> gate
  rest_mut["playlist::rest::mutation"] --> cmd
  rest_mut --> live["resolve::live"]
  rest_persist["playlist::rest::persist"] --> cmd
  rest_persist --> live
  rest_persist --> mint["resolve::mint"]
  rest_persist --> snapshot["dispatch::snapshot"]
  live --> adv
  live --> cmd
  live --> writeback["playlist::player_writeback"]
  live --> dur["resolve::duration"]
  live --> thumb
  live --> snapshot
  live --> store["room::store"]
  first["resolve::first_play"] --> cmd
  first --> mint
  mint --> cmd
  mint --> reclaim["resolve::reclaim"]
  reclaim --> live
  reclaim --> cmd
  stale["resolve::stale_refresh"] --> live
  stale --> fanout["hub::fanout"]
  stale_refresh["resolve::stale_refresh::refresh"] --> mint
  stale_refresh --> cmd
  stale_refresh --> snapshot
  dur --> cmd
  dur --> writeback
  dur --> thumb
  dur --> playback
  dur --> store
  thumb --> store
  backend["hub::backend"] --> store_join["dispatch::store_join"]
  backend --> store
  ticker["hub::ticker"] --> wait["room::playback::wait"]
  ticker --> sponsor["room::playback::sponsor"]
  ticker --> s2c["dispatch::s2c"]
  cache["hub::room_cache"] --> store
  play["hub::playlist"] --> live
  play --> dur
  play --> thumb
  play --> fanout
  hlocal["hub::local_media"] --> cmd
  hlocal --> local
  hlocal --> store
  hlocal --> snapshot
  hprev["hub::preview"] --> prev
  hprev --> prev_jf
  hprev --> live
  hprev --> router
  changes["hub::changes"] --> snapshot
  changes --> s2c
  departure["hub::departure"] --> s2c
  owned["listing::owned_rooms"] --> thumb
```

## Workspace crates used

```mermaid
graph LR
  realtime["bakawatch-realtime"] --> schema["bakawatch-schema"]
  realtime --> store["bakawatch-store"]
  realtime --> media["bakawatch-media"]
  realtime --> egress["bakawatch-egress"]
  realtime --> ratelimit["bakawatch-ratelimit"]
  realtime --> telemetry["bakawatch-telemetry"]
  ws["bakawatch-ws"] --> realtime
  api["bakawatch-api"] --> realtime
```

External crates: `tokio`, `tracing`, `serde`, `serde_json`, `thiserror`,
`argon2`, `base64`, `rand`, `url`, `futures-util`, `num-traits`, `yt-dlp`.

## Cross-cutting behaviour

**Pure reducers + fenced persistence.** Most mutations are pure functions over
`RoomState` (`room/state.rs`, `room/playback/*`, `room/presence/*`,
`room/security.rs`, `rooms/playlist/cmd.rs`, `rooms/playlist/advance.rs`,
`rooms/playlist/local.rs`). Persistence goes through `room::store::room_state_update`
(load → mutate a clone → compare-and-set on `revision`, up to
`ROOM_STATE_CAS_MAX_ATTEMPTS` = 8 attempts) or, on the HTTP paths,
the fenced CAS write directly. Both publish the merged record on the room's
state channel inside the store.

**Revision semantics.** `RoomState::revision` is the CAS fence and the pub/sub
ordering key. `revision` moves on rooms/playlist/structural changes and
drives `room:control`. `generation` moves on playback commands and on ownership
transfers. The store assigns the stored `revision`; helpers here only set
`expected + 1` before a CAS.

**Fan-out.** All S2C events go through `hub::fanout::Fanout`, an in-process
`tokio::sync::broadcast` (capacity 1024, no Valkey pub/sub for S2C). Valkey
pub/sub is used only to feed `hub::room_cache` with room state. Events are
`FanoutEvent::room(room, message)` or `FanoutEvent::room_target(room, user,
message)`, where `message` is a typed `ServerMessage`; each socket filters by
its joined rooms, and the transport serialises the message on the way out.

**Errors.** Each layer has its own refusal enum mapped by the caller to a wire
code: `RoomStateUpdateError`, `SlugError`, `AdmissionError`, `KickRefusal`,
`RoleRefusal`, `SettingsRefusal`, `DeleteError`, `RequestError`,
`PlaylistCmdError`, `PlaylistRestError`, `PreviewError`, `PresenceError`,
`JoinReject`. Conflict exhaustion on the CAS loop maps to the transient
`internal` nack.

**Action log.** Bounded (`room_action_log_limit`, clamped 1..=1000 by
`room::actionlog::action_log_limit`); `append_action_log` drops oldest first.

## State machines documented

| Machine | File |
| --- | --- |
| Buffering wait (`playback.wait`, waived, capped) | [room-playback.md](room-playback.md) |
| SponsorBlock skip (pending / fired / cancelled / undone) | [room-playback.md](room-playback.md) |
| Playlist item ingest (`resolving` → `ready` / `error`) | [playlist.md](playlist.md) |
| Room lifecycle (claim → empty → swept / deleted, rename) | [room-lifecycle.md](room-lifecycle.md) |
| Resolve queue + resolve lease (queued → running → settled) | [resolve.md](resolve.md) |
| Join admission decision | [dispatch.md](dispatch.md) |

## Files

| File | Contents |
| --- | --- |
| [config.md](config.md) | `RealtimeArgs`, `WsConfig`, `test_config` |
| [identity.md](identity.md) | anonymous identity, argon2id wrappers, join passwords |
| [listing.md](listing.md) | admin room page, owned room cards |
| [room.md](room.md) | `room::state`, `room::store` CAS, ownership, actionlog, gate, security, display name, moderation, kick, role |
| [room-playback.md](room-playback.md) | playback commands, buffering wait, SponsorBlock skip, presence, cursors |
| [room-settings.md](room-settings.md) | `PATCH /api/rooms/{id}/settings` pipeline |
| [room-lifecycle.md](room-lifecycle.md) | admission, slugs, creation, deletion, sweep |
| [playlist.md](playlist.md) | reducers, advance, import, local files, player write-backs |
| [playlist-preview.md](playlist-preview.md) | preview enumeration (yt-dlp and Jellyfin) |
| [playlist-rest.md](playlist-rest.md) | REST auth, mutate driver, persist/fan-out, resolve follow-up |
| [resolve.md](resolve.md) | resolve queue, live resolver, first play, mint, duration, thumbnail, reclaim, stale refresh |
| [hub.md](hub.md) | hub state, backend, registry, fan-out, room cache, ticker, local media |
| [dispatch.md](dispatch.md) | join flow, join_core, store join, router, S2C constructors, snapshot |
| [workers-seen.md](workers-seen.md) | spawned tasks and loops (file + function only) |

Related existing docs: `docs/crate-dependencies.md`, `docs/data-model.md`,
`docs/configuration.md`, `docs/telemetry.md`, `docs/buffering-wait.md`.
