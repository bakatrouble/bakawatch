# Shared room payloads: fan-out, join, presence, snapshot, notices

Files: `crates/schema/src/shared/mod.rs`, `shared/fanout.rs`,
`shared/room/mod.rs`, `shared/room/join.rs`, `shared/room/presence.rs`,
`shared/room/snapshot.rs`, `shared/room/notices/{mod,admission,error,lifecycle,session}.rs`.

## `shared/mod.rs`

Re-exports every shared type; the modules are the vocabulary:

```
fanout, media, playback, playlist, room
```

## `FanoutEvent` (`shared/fanout.rs`)

Not a wire type. The server-to-client event carried on the in-process channel;
the channel itself is in `bakawatch-realtime` (`fanout`).

| Field | Type | Meaning |
| --- | --- | --- |
| `room_id` | `Option<String>` | Delivers only to sockets that joined the room; `None` broadcasts |
| `target_user_id` | `Option<String>` | Narrows to one user's sockets (P2P signaling) |
| `value` | `ServerMessage` | The typed S2C message (`crate::ws::ServerMessage`) |

| Constructor | Result |
| --- | --- |
| `broadcast(value)` | `room_id: None`, `target_user_id: None` |
| `room(room_id, value)` | room-scoped |
| `room_target(room_id, user_id, value)` | room- and user-scoped |

`delivers_to(&HashSet<String>, Option<&str>) -> bool` is the transport filter:
rejects when the event names a room the socket did not join, and when it names
a target user other than the socket's user.

## Join and delete (`shared/room/join.rs`)

### `SessionKind`

`#[serde(rename_all = "lowercase")]`: `room` (default), `player`, `control`,
`embed`.

### `RoomJoinMessage` — `room:join`

A new `roomId` performs room creation. Anonymous sockets send `userId +
userSecret`; session-cookie users omit both.

| Field | JSON | Optional | Notes |
| --- | --- | --- | --- |
| `msg_type` | `type` | no (default `""`) | `room:join` |
| envelope | flat | — | `requestId`, `roomId`, `sourceUserId` |
| `user_id` | `userId` | yes | Anonymous identity handle |
| `user_secret` | `userSecret` | yes | Anonymous secret; the server stores only a hash |
| `join_password` | `joinPassword` | yes | When the room has one |
| `username` | `username` | yes | Display name for anonymous users |
| `session_kind` | `sessionKind` | no (default) | `room` |

### `RoomDeleteMessage` — `room:delete`

| Field | JSON | Optional | Notes |
| --- | --- | --- | --- |
| `msg_type` | `type` | no | `room:delete` |
| envelope | flat | — | |
| `confirm` | `confirm` | yes, lenient string | Must match the slug; a mismatch nacks `room:error` / `confirm_mismatch`; a wrongly typed value reads as absent and then mismatches |

Owner-only. Ownership is proven from the last `room:join`. Success fans out
`room:deleted` and the transport closes member sockets.

## Presence messages (`shared/room/presence.rs`)

### `ParticipantUpdateMessage` — `participant:update`

Presence heartbeat and per-viewer playback write-back. All fields optional;
provided fields patch the sender's participant entry. Fanned out as
`presence:batch` (~2 s cadence or on change).

| Field | JSON | Optional | Notes |
| --- | --- | --- | --- |
| `msg_type` | `type` | no | `participant:update` |
| envelope | flat | — | |
| `paused` | `paused` | yes | Sender's player paused |
| `loading` | `loading` | yes | Sender buffering |
| `error` | `error` | yes, three-state | Absent = no change; `null`/`""` clears; string sets |
| `current_time_ms` | `currentTimeMs` | yes | Must be finite and `>= 0` (validated by the handler) |

### `SeekPreviewMessage` — `seek:preview`

Sets `playback.seekPreview` (never moves the anchor) and fans out
`room:control`.

| Field | JSON | Optional | Notes |
| --- | --- | --- | --- |
| `msg_type` | `type` | no | `seek:preview` |
| envelope | flat | — | |
| `target_ms` | `targetMs` | yes, lenient finite | Required when `active` is true; must be finite in `0..=1 day`; ignored when `active` is false |
| `active` | `active` | **no** | Required; missing or wrongly typed nacks `invalid_payload` |

### `ViewerMediaPreferencesMessage` — `viewer:media:preferences`

Per-viewer, per-item media choice. `itemId` must exist in the playlist or the
message nacks `invalid_payload`. At most 50 items per viewer, oldest evicted.
Stored privately; success answers and fans out nothing.

| Field | JSON | Optional | Notes |
| --- | --- | --- | --- |
| `msg_type` | `type` | no | `viewer:media:preferences` |
| envelope | flat | — | |
| `item_id` | `itemId` | yes | Playlist item the choice applies to |
| `stream_id` | `streamId` | yes, three-state | Rendition; `null` clears |
| `text_track_id` | `textTrackId` | yes, three-state | Caption track; `null` disables captions explicitly |
| `audio_track_id` | `audioTrackId` | yes, three-state | Audio track; `null` clears to the item default |

### `CursorPointMessage` — `cursor:point`

Sets `playback.pointers[sender]` and fans out `room:control`; never moves the
anchor and never bumps the revision. Any joined viewer may send it, guests
included.

| Field | JSON | Optional | Notes |
| --- | --- | --- | --- |
| `msg_type` | `type` | no | `cursor:point` |
| envelope | flat | — | |
| `active` | `active` | **no** | `true` places/moves, `false` clears |
| `x` | `x` | yes, lenient finite | Required when active; finite in `0..=1` inside the picture rect |
| `y` | `y` | yes, lenient finite | Same |

## Snapshot and control (`shared/room/snapshot.rs`)

### `PlaybackPosition`

`{ playback: Playback }`. Shared by `RoomStateView` and `RoomPlaybackPayload`.
`of(state)` clones the playback block.

### `RoomStateView`

| Field | JSON | Notes |
| --- | --- | --- |
| `playlist` | `playlist` | Ordered `PlaylistItem` list |
| `position` | `position` | `PlaybackPosition` |
| `revision` | `revision` | Live fence: every commit moves it. The client ordering key within one room instance |
| `instance_id` | `instanceId` | The room instance (a uuid, fixed at creation, kept across renames). A frame of another instance is never applied |

Used by the snapshot, the join/ticker `room:control`, and the REST playlist
state response.

### `RoomSnapshotPayload`

| Field | JSON | Notes |
| --- | --- | --- |
| `room_id` | `roomId` | Repeats the envelope's room id |
| `owner_id` | `ownerId` | Persisted owner |
| `display_name` | `displayName` | `Option`; serialized as `null` when unset (renders as the slug) |
| `state` | `state` | `RoomStateView` |
| `participants` | `participants` | `HashMap<userId, Participant>` |
| `action_log` | `actionLog` | `ActionLogSnapshotEntry`; newest first, `payload?` is the typed detail |
| `room_security` | `roomSecurity` | Public view; never hash/salt |
| `youtube_iframe` | `youtubeIframe` | Effective value (room override over server default) |
| `youtube_iframe_override` | `youtubeIframeOverride` | `Option`; `null` when unset |
| `sponsor_block` | `sponsorBlock` | `SponsorBlockView` with every known category filled |
| `permanent` | `permanent` | Custom-slug rooms are permanent; random-slug rooms are swept |
| `updated_at` | `updatedAt` | Server clock (ms) of the room's last update |
| `generation` | `generation` | Room generation |

`SponsorBlockView`: `{ enabled: bool, categories: BTreeMap<String, SponsorMode> }`.
`sponsor_block_view(state)` fills defaults via `SponsorBlockSettings::effective`.

`snapshot_payload(state, youtube_iframe_default, permanent)` builds the whole
projection; `displayName` unknown future state fields never ride along because
every field is listed explicitly.

### `RoomSnapshotMessage` — `room:snapshot`

`{ type, roomId, payload: RoomSnapshotPayload }`. Emitted on join and after
every mutation. `new(room_id, payload)` and `TYPE` are provided.

### `RoomStructurePayload`

`{ roomId, state: RoomStateView }`. Built by `of(state)`.

### `RoomPlaybackPayload`

`{ generation, position: PlaybackPosition, updatedAt, serverWallNowMs }`.
Built by `of(state, server_wall_now_ms)`.

### `RoomControlPayload`

`#[serde(untagged)]` enum: `Structure(RoomStructurePayload)` or
`Playback(RoomPlaybackPayload)`; the consumer tells them apart by their keys.

### `RoomControlMessage` — `room:control`

`{ type, roomId, payload: RoomControlPayload }`. `structure(state)` and
`playback(state, server_wall_now_ms)` build the two shapes. The structure shape
is emitted on join, when the cached playlist or generation changes (the ticker
compares them), and the playback shape on each playback mutation. Both
shapes carry `instanceId`; the web client drops frames of another instance and
frames older than the newest it applied for the instance (see
`flows/ws/07-server-state.md`).

### `PresenceEntry`

| Field | JSON | Notes |
| --- | --- | --- |
| `user_id` | `userId` | |
| `role` | `role` | `Role` |
| `username` | `username` | `Option`; serialized as `null` when unset |
| `connected_at` | `connectedAt` | RFC 3339 instant |
| `presence` | `presence` | Nested `PresenceFields` heartbeat plus per-item preferences |

### `PresenceBatchBody` / `PresenceBatchMessage`

`PresenceBatchBody { roomId, entries }`. `PresenceBatchMessage { type, roomId,
payload: PresenceBatchBody }`. One entry per participant; ~250 ms cadence per
the doc comment.

## Notices (`shared/room/notices/`)

### Admission (`admission.rs`)

`RoomJoinRejectedPayload`: `{ reason, roomId }` where `roomId` is `null` when no
room was resolved.

`RoomJoinRejectedMessage` — `room:join:rejected`: `{ type, payload }` (no
top-level `roomId`). Documented reasons: `password_required`,
`invalid_password`, `room_not_found`, `invalid_payload`, `rate_limited`,
`identity_mismatch`.

`AdmissionChangedPayload`: `{ roomId, security: RoomSecurityPublic,
revision }` (the live revision of the commit).

`AdmissionChangedMessage` — `room:admission:changed`: `{ type, roomId, payload }`.
Built by `of(state)`; never carries the password hash/salt.

### Error (`error.rs`)

`RoomErrorPayload`: `{ code, reason?, retryAfterMs? }`; `reason` and
`retryAfterMs` are omitted when absent. `retryAfterMs` rides only on
`rate_limited`.

`RoomErrorMessage` — `room:error`: `{ type, payload }` (no `roomId`).
Constructors: `new(code, retry_after_ms)` and `with_reason(code, reason)`.

Documented codes: `invalid_payload`, `unauthorized`, `rate_limited`,
`room_not_found`, `internal`, `target_not_in_room`, `preview_not_found`,
`confirm_mismatch`,
`playlist_limit`, `ssrf_blocked`, `resolve_failed`, `cannot_change_owner`,
`item_not_found`.

### Lifecycle (`lifecycle.rs`)

`RoomDeletedPayload { roomId }`;
`RoomDeletedMessage` — `room:deleted`: `{ type, roomId, payload }`. Fanned out
to every socket; the transport then closes member sockets.

`RoomRenamedPayload { roomId, nextRoomId }`;
`RoomRenamedMessage` — `room:renamed`: `{ type, roomId, payload }`. Fanned out
on the old slug's channel; clients re-join `nextRoomId`. Wrapped by
`ServerMessage::RoomRenamed` and built by `room_renamed_event` in
`crates/realtime/src/dispatch/s2c.rs` (see
[02-ws-server.md](02-ws-server.md)).

`RoomKickedPayload { roomId }`;
`RoomKickedMessage` — `room:kicked`: `{ type, roomId, payload }`. Sent only to
the removed user's sockets; the transport drops membership, and the user may
rejoin at once.

### Session (`session.rs`)

`SessionCapabilitiesPayload`: `{ roomId, userId, role, canMutate,
viewerToken? }`. `viewerToken` is present only for local-file rooms.
`SessionCapabilitiesMessage` — `session:capabilities`: `{ type, roomId, payload }`.
`new(room_id, user_id, role, viewer_token)` sets `can_mutate = role != Guest`.

`SessionClockPayload`: `{ serverNowMs, rttMs }` (both `u64`).
`SessionClockMessage` — `session:clock`: `{ type, payload }`; no `roomId`, no
`requestId`.
