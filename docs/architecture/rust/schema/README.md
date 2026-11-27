# `bakawatch-schema` architecture

`crates/schema` holds every message and DTO shape the server and clients share:
the WebSocket protocol, payloads used by both WS and HTTP, the room record and
its value types, the HTTP request/response DTOs, and the account view the store
hands upward.

The crate is pure serde data with no transport: dependencies are `serde` and
`serde_json`. One optional feature, `sea-orm`, lets the store derive the
entity traits (`EnumIter`, `DeriveActiveEnum`) on the closed enums (`OwnerKind`,
`Role`, `SiteRole`, `ItemSourceKind`, `SponsorCategory`, `SponsorActionType`,
`AuditAction`). Nothing else in the crate depends on SeaORM, and the crate
builds without the feature. Doc comments marked `@openapi`, `@asyncapi`, `@channel`,
`@receive` and `@route` are consumed by `oas-forge` through the crate's
`build.rs`, which writes `docs/asyncapi/asyncapi.yaml`; `ws::asyncapi_root` is a
never-called function whose doc block anchors the document header.

## Documents

| File | Contents |
| --- | --- |
| [01-ws-envelope-client.md](01-ws-envelope-client.md) | `ws` root, `Envelope` and lenient decoders, `ClientMessage`, rate-limit kinds, client media and signal messages |
| `tri_state.rs` | `opt_opt`: the absent / null / value decoder shared by the HTTP PATCH body and the presence messages (see [01](01-ws-envelope-client.md)) |
| [02-ws-server.md](02-ws-server.md) | `ServerMessage` and the server media messages |
| [03-shared-room.md](03-shared-room.md) | Fan-out event, join/delete, presence C2S messages, snapshot and control payloads, notices |
| [04-shared-playback-playlist.md](04-shared-playback-playlist.md) | Playback mode and commands, playlist commands, preview/import views |
| [05-room-record.md](05-room-record.md) | `RoomState` and every nested value type, the durable/ephemeral split, the action-log projection, SponsorBlock, `Caller` |
| [06-http-dtos.md](06-http-dtos.md) | Every HTTP request, response and query type with its endpoint |
| [07-message-index.md](07-message-index.md) | One-page lists: every C2S message type, every S2C message type, every HTTP type |

## Module map

```mermaid
graph TD
  lib["lib.rs"]
  ws["ws/: envelope, client, server"]
  shared["shared/: fanout, media, playback, playlist, room"]
  room["room/: state, split, playback, presence, sponsor, action_detail, actionlog, caller"]
  http["http/: account, admin, media, rooms, system"]
  account["account.rs: AccountView"]
  lib --> ws
  lib --> shared
  lib --> room
  lib --> http
  lib --> account
  ws --> shared
  ws --> room
  shared --> room
  http --> shared
  http --> room
```

Dependency direction inside the crate: `ws` uses `shared` and `room`; `shared`
uses `room`; `http` uses `shared` and `room`; `room` uses nothing else.

## Serialization conventions

* C2S structs use `#[serde(rename_all = "camelCase")]`, a `type` field with
  `#[serde(rename = "type", default)]`, and `#[serde(flatten)] envelope`.
* S2C structs use `#[serde(rename_all = "camelCase")]` and a `type` field with
  `#[serde(rename = "type")]` (no default; emitters always set it).
* Envelope meta is `requestId`, `roomId`, `sourceUserId`.
* Two different S2C layouts exist: `room:snapshot`, `room:control`,
  `presence:batch`, the notices, and `local-media:*` wrap their body in a
  nested `payload` object or named fields; `playlist:preview:result` is flat
  (`previewId`, `truncated`, `totalCount`, `entries` at the top level). Which
  is which is listed per message.
* Fields documented `skip_serializing_if` are absent on the wire when empty,
  `None`, or false-by-default as stated; consumers must tolerate absence.

## Workers seen

None. This crate defines types only: no tasks, loops, subscribers or timers.
The fan-out channel itself lives in `bakawatch-realtime` (`fanout`), and the
WS transport that serializes `ServerMessage` lives in `bakawatch-ws`.
