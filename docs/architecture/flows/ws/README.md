# WebSocket messages: inventory, paths, and effects

Scope: every message type on `GET /api/ws`, client→server (C2S) and
server→client (S2C), with the code path each one takes from the frame on the
wire to the store and back out to sockets, and the frontend reaction.

Sources read for this folder (all lines):

- `crates/schema/src/ws/**` — the wire unions, envelope, and per-message structs.
- `crates/schema/src/shared/**` — the payload structs (playback, playlist,
  presence, room notices, snapshot, fanout).
- `crates/ws/src/**` — transport, inbound handlers, signaling.
- `crates/realtime/src/**` — dispatch (join, router, s2c, snapshot), hub
  (fanout, registry, ticker, cache, local media, ABR, preview, playlist),
  room rules (gate, playback, presence, sponsor, wait, delete, kick, role,
  settings), playlist reducers, resolve queue.
- `crates/store/src/**` — room record (durable SQL half + ephemeral Valkey
  half), CAS, pub/sub publish, local-media meta, previews.
- `crates/media/src/local/**` — provider relay (`local-media:read` emission),
  ABR validation.
- `crates/ratelimit/src/room.rs` — the WS buckets.
- `web/src/realtime/**`, `web/src/stores/**`, `web/src/composables/**`,
  `web/src/pages/{Room,Player,Control,Embed}.vue` — the browser side.
- `src/docs/asyncapi.yaml` — the generated document, used as the cross-check.

## Files

| File | Contents |
| --- | --- |
| [01-transport.md](01-transport.md) | Socket lifecycle, frame parsing, typed union, `requestId` dedupe, gate + rate-bucket order, fan-out filtering, close codes, error construction. |
| [02-client-room.md](02-client-room.md) | `room:join`, `room:delete`. |
| [03-client-playback.md](03-client-playback.md) | `playback:play`, `playback:pause`, `playback:seek`, `playback:rate`, `playback:loop:video`, `sponsorblock:cancel`, `sponsorblock:undo`. |
| [04-client-playlist.md](04-client-playlist.md) | `playlist:select`, `playlist:advance`, `playlist:item:error`, `playlist:item:duration`, `playlist:item:title`, `playlist:preview`. |
| [05-client-presence.md](05-client-presence.md) | `participant:update`, `seek:preview`, `cursor:point`, `viewer:media:preferences`. |
| [06-client-local-media.md](06-client-local-media.md) | `local-media:chunk`, `local-media:ready`, `local-media:abr:publish`, `viewer:remint`, `local-media:webrtc:signal`. |
| [07-server-state.md](07-server-state.md) | `room:snapshot`, `room:control`, `presence:batch` — the room-state frames and every emitter. |
| [08-server-notices.md](08-server-notices.md) | `room:deleted`, `room:renamed`, `room:kicked`, `room:join:rejected`, `room:admission:changed`, `session:capabilities`, `session:clock`, `room:error`. |
| [09-server-media.md](09-server-media.md) | `playlist:preview:result`, `local-media:read`, `local-media:ready` (reply), `local-media:webrtc:signal` (receive). |
| [10-web-client.md](10-web-client.md) | Browser transport, envelope flattening, handler registry, which stores/UI each frame changes, and frames with no consumer. |
| [11-asyncapi-check.md](11-asyncapi-check.md) | The per-name cross-check against `src/docs/asyncapi.yaml`, plus every mismatch found. |

## Wire envelope

C2S frames are flat: `{type, requestId?, roomId?, sourceUserId?, …fields}`.
`Envelope` (`crates/schema/src/ws/envelope.rs`) is flattened into each message
struct, so the meta fields sit beside the message fields.
`requestId` is optional everywhere except `local-media:chunk`, where it is
required and doubles as the dedupe id.

S2C frames come in three shapes (all built from typed structs, never ad hoc
`json!` except the two `local-media:read` builders in
`crates/media/src/local/relay.rs`):

1. `{type, roomId, payload: {...}}` — most room notices. `roomId` is at the
   top level *and* repeated inside `payload` for snapshot, control, admission,
   capabilities, presence, deleted, renamed, kicked.
2. `{type, payload: {...}}` with no room — `room:error`,
   `room:join:rejected` (its `payload.roomId` is nullable), `session:clock`.
3. Fully flat — `playlist:preview:result`, `local-media:read`,
   `local-media:ready` (the ABR reply), `local-media:webrtc:signal` (the
   forwarded signal).

`session:clock` and `room:error` carry neither a room nor a `requestId`;
`room:join:rejected` has no top-level room and no `requestId` either (its
`payload.roomId` is nullable).

AsyncAPI convention in this document: operations annotated `action: send`
are the messages the **client** sends (`@send` on the handler), `action:
receive` are the messages the **client** receives (`@receive` on the
emitter). Read per the AsyncAPI specification — where `action` describes the
application/server — the two labels are inverted. See
[11-asyncapi-check.md](11-asyncapi-check.md).

## Message inventory

39 AsyncAPI message entries over 37 distinct wire names: `local-media:ready`
and `local-media:webrtc:signal` each carry one C2S and one S2C entry.

### Client → server (24)

| Wire `type` | Gate | Bucket | One-line summary | Doc |
| --- | --- | --- | --- | --- |
| `room:join` | none | none | Join or create a room; answers snapshot + capabilities, or a rejection. | [02](02-client-room.md) |
| `room:delete` | owner only | none | Delete the room; fans `room:deleted` and the sockets close. | [02](02-client-room.md) |
| `playback:play` | mutate | `playback_toggle` | Unpause from the projected playhead. | [03](03-client-playback.md) |
| `playback:pause` | mutate | `playback_toggle` | Pause from the projected playhead. | [03](03-client-playback.md) |
| `playback:seek` | mutate | `playback_seek` | Move the anchor, clamped to the item duration. | [03](03-client-playback.md) |
| `playback:rate` | mutate | none | Set the playback rate (0.25–3.0). | [03](03-client-playback.md) |
| `playback:loop:video` | mutate | none | Set the video loop mode (`off`/`once`/`always`). | [03](03-client-playback.md) |
| `sponsorblock:cancel` | mutate | none | Cancel the pending SponsorBlock skip. | [03](03-client-playback.md) |
| `sponsorblock:undo` | mutate | none | Undo the last automatic SponsorBlock skip. | [03](03-client-playback.md) |
| `playlist:select` | mutate | none | Always rejected with `selection_locked`. | [04](04-client-playlist.md) |
| `playlist:advance` | reason-gated | none | Advance the queue (`skip` needs mutate, `ended` any joined member). | [04](04-client-playlist.md) |
| `playlist:item:error` | mutate | none | Record a player error string on an item. | [04](04-client-playlist.md) |
| `playlist:item:duration` | mutate | none | Stamp an item duration. | [04](04-client-playlist.md) |
| `playlist:item:title` | mutate | none | Rename an item from the player. | [04](04-client-playlist.md) |
| `playlist:preview` | mutate | `playlist_preview` | SSRF-gated flat playlist enumeration; answers `playlist:preview:result`. | [04](04-client-playlist.md) |
| `participant:update` | none | `participant_update` | Patch the sender's presence heartbeat. | [05](05-client-presence.md) |
| `seek:preview` | mutate | `seek_preview` | Set/clear the room's live scrub indicator. | [05](05-client-presence.md) |
| `cursor:point` | none | `cursor_point` | Set/clear the sender's shared pointer. | [05](05-client-presence.md) |
| `viewer:media:preferences` | mutate | none | Store the sender's per-item stream/caption/audio choice. | [05](05-client-presence.md) |
| `local-media:chunk` | mutate | none | Provider answer to a parked `local-media:read` (JSON or binary). | [06](06-client-local-media.md) |
| `local-media:ready` | mutate | none | Announce a provider-held file; flips a waiting playlist item to ready. | [06](06-client-local-media.md) |
| `local-media:abr:publish` | mutate | none | Publish 1–8 renditions for a parent file; answers `local-media:ready`. | [06](06-client-local-media.md) |
| `viewer:remint` | none | none | Rotate the range-route capability; answers `session:capabilities`. | [06](06-client-local-media.md) |
| `local-media:webrtc:signal` | none | `webrtc_signal` | Forward an offer/answer/ICE to one participant. | [06](06-client-local-media.md) |

"mutate" is `gate::can_mutate`: room role owner or moderator, on every
session kind (`crates/realtime/src/room/gate.rs`).

### Server → client (15 names)

| Wire `type` | Shape | Recipients | One-line summary | Doc |
| --- | --- | --- | --- | --- |
| `room:snapshot` | room + payload | room / sender on join | Full public room projection. | [07](07-server-state.md) |
| `room:control` | room + payload (two shapes) | room / sender on no-op | Structure revision or playback anchor notice. | [07](07-server-state.md) |
| `presence:batch` | room + payload | room | One entry per participant, ~250 ms cadence. | [07](07-server-state.md) |
| `room:deleted` | room + payload | room, then close | The room is gone. | [08](08-server-notices.md) |
| `room:renamed` | room + payload | old slug's room | The room moved to a new slug. | [08](08-server-notices.md) |
| `room:kicked` | room + payload | target user only | This user was removed from the room. | [08](08-server-notices.md) |
| `room:join:rejected` | payload | sender | Join refused, with the wire reason. | [08](08-server-notices.md) |
| `room:admission:changed` | room + payload | room | Public admission view changed. | [08](08-server-notices.md) |
| `session:capabilities` | room + payload | sender / target user | Role, `canMutate`, optional `viewerToken`. | [08](08-server-notices.md) |
| `session:clock` | payload | sender | One per pong: `serverNowMs`, `rttMs`. | [08](08-server-notices.md) |
| `room:error` | payload | sender / target user | Refusal with a code, optional `reason`/`retryAfterMs`. | [08](08-server-notices.md) |
| `playlist:preview:result` | flat | sender | Stored preview entries for one `playlist:preview`. | [09](09-server-media.md) |
| `local-media:read` | flat | room (addressed by `targetUserId`) | Ask the provider for a byte range. | [09](09-server-media.md) |
| `local-media:ready` | flat | sender | The ABR record was stored for the parent file. | [09](09-server-media.md) |
| `local-media:webrtc:signal` | flat | target user only | Forwarded offer/answer/ICE with `fromUserId`. | [09](09-server-media.md) |

## Error codes seen on `room:error`

| Code | Emitted by |
| --- | --- |
| `invalid_payload` | transport parse failure, router (no handler / bad typed payload), every handler validation, preview shape failures |
| `unauthorized` | router gate, `gate::authorize` in the direct handlers, `playlist:advance` op, ABR ownership, `delete_room` |
| `rate_limited` | router bucket denial (`retryAfterMs` set) |
| `room_not_found` | `room:delete`, every `update_room`-backed handler, preview, `local-media:abr:publish` |
| `internal` | store/backend failures everywhere (fail closed) |
| `target_not_in_room` | `local-media:webrtc:signal` (target not a participant, or unknown room) |
| `confirm_mismatch` | `room:delete` (`confirm` ≠ slug) |
| `selection_locked` | `playlist:select` |
| `item_not_found` | playlist write-backs on an unknown item id |
| `playlist_limit` | playlist reducers; reachable only from the REST add path (the socket path has no add) |
| `ssrf_blocked` | `playlist:preview` URL validation (`reason` set) |
| `resolve_failed` | `playlist:preview` enumeration failure (`reason` set); a failed media resolve is stored on the item as `ingestError`, not sent as this code |
| `preview_timeout` | `playlist:preview` enumeration timeout (`reason` set) |
| `not_a_playlist` | `playlist:preview` on a single Jellyfin item link |

`room:join:rejected` instead carries a `reason` string:
`password_required`, `invalid_password`, `create_forbidden`, `slug_taken`,
`slug_invalid`, `custom_slug_requires_login`, `identity_mismatch`. The
`rate_limited` is constructed when the `(room, user)` `room:join` bucket is
spent (`crates/realtime/src/dispatch/store_join.rs`).
