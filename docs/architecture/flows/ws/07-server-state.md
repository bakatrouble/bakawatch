# Server → client: room state frames

Sources: `crates/schema/src/shared/room/snapshot.rs`,
`crates/schema/src/ws/server.rs`,
`crates/realtime/src/dispatch/{s2c,snapshot,mod}.rs`,
`crates/realtime/src/hub/{ticker,departure,playlist,changes,local_media}.rs`,
`crates/ws/src/inbound/{join,playback,presence_media,cursor_point}.rs`,
`crates/realtime/src/playlist/rest/persist.rs`,
`crates/realtime/src/resolve/{duration,thumbnail,stale_refresh}`,
`crates/realtime/src/room/participant_kick.rs`,
`web/app/stores/room.ts`, `web/app/realtime/envelope.ts`.

Three message types carry the room's live state. All three are built from typed
structs in `crates/schema/src/shared/room/snapshot.rs` and wrapped by a
`ServerMessage` variant (`crates/schema/src/ws/server.rs`); the
in-process fan-out carries that typed message, and the transport serialises it
on the way out.

## `room:snapshot`

### Wire shape

`{type: "room:snapshot", roomId, payload: RoomSnapshotPayload}`.

| `payload` field | Type | Source |
| --- | --- | --- |
| `roomId` | string | `state.roomId` (repeated beside the top-level `roomId`) |
| `owners` | string[] | user ids holding the owner role, sorted |
| `displayName` | string \| null | room display name |
| `state.playlist` | `PlaylistItem[]` | full queue; each item is the durable fields merged with its resolver output |
| `state.position.playback` | `Playback` | anchor block (see below) |
| `state.revision` | u64 | mutation counter |
| `participants` | map userId → `Participant` | `{role, username?, connectedAt, ...PresenceFields}` |
| `actionLog` | `ActionLogSnapshotEntry[]` | newest first (`Vec<ActionLogSnapshotEntry>::from(&RoomState)`); `payload?` is the typed action detail, omitted when the entry has none |
| `roomSecurity` | public view | `joinPasswordEnabled`, `joinPasswordUpdatedAt?`, `admissionVersion`, `defaultJoinRole` (never hash/salt) |
| `youtubeIframe` | bool | room override over the server default |
| `youtubeIframeOverride` | bool \| null | raw per-room override |
| `sponsorBlock` | `{enabled, categories: map<string, mode>}` | defaults filled in |
| `permanent` | bool | custom-slug rooms are permanent |
| `updatedAt` | i64 | server clock of the last update |
| `generation` | u64 | room generation |

`Playback`: `paused`, `playbackRate`, `timelineAnchorMs`, `serverNowMs`, and optional `seekPreview`, `pointers`, `wait`, `waived`,
`stallNotice`, `sponsor` (each omitted when empty).

`PlaylistItem`: `id`, `name`, `sourceKind`, `sourceUrl`, optional
`durationSeconds`, `durationMs`, `thumbnailUrl`, `author`,
`importedFromPlaylistId`, `localMediaId`, `localMimeType`, `localSizeBytes`,
`localOriginUserId`, `chapters`, `sponsorSegments` (durable), and the resolver
fields `playbackMode`, `playableUrl`, `ingestStatus`, `ingestError`, `isLive`,
`mediaStreams`, `textTracks`, `audioTracks`, `unavailableTextTracks`,
`defaultStreamId` (from the item's Valkey key; absent means pending). The wire
names are unchanged, and the flattened `extra` map is gone.

### Emitters

| Emitter | Recipients | Trigger |
| --- | --- | --- |
| `inbound::join::handle_join` (via `join_core::join_events`) | sender only | accepted join |
| `inbound::playback::handle_playback` | room | a playback command that changed state (after `room:control`) |
| `hub::playlist::run_playlist_command` | room | any accepted playlist command |
| `hub::playlist::run_resolve_job` | room (errors targeted at the actor) | a queued lazy-item resolve finished |
| `hub::playlist::spawn_background_jobs` | room | duration probe / thumbnail render finished |
| `hub::local_media::mark_ready` | room | `local-media:ready` flipped a waiting item |
| `playlist::rest::persist::update_and_fanout` | room | REST add URL / add local / move / remove / retry / import |
| `hub::changes::publish_room_changed` | room | REST settings PATCH, participant kick, participant role change |
| `resolve::stale_refresh` (`refresh.rs`) | room | a stale upstream URL was refreshed |

```mermaid
sequenceDiagram
    participant H as Handler
    participant B as "RoomBackend update_room"
    participant S as "store.live"
    participant F as "Fanout"
    participant W as "all room sockets"
    H->>B: update_room(room, mutate)
    B->>S: get_state + cas_state (revision + 1)
    S->>S: publish room:{id}:state (cache invalidation)
    B-->>H: saved state
    H->>F: FanoutEvent::room(room, room:snapshot)
    F->>W: fan-out filtered by joined rooms
```

### Client reaction

`envelope.flattenMessage` hoists `payload` fields flat and rewrites
`state.position.playback.timelineAnchorMs` to `positionMs`; the `room` store's
`onSnapshot` then replaces rows, action log, participants, IFrame flags, display
name, and SponsorBlock settings, and re-baselines the control clock
(`advanceControlClock(..., baseline = true)`). `useRoomSecurity` and
`useViewerMediaPreferences` also subscribe to `room:snapshot` for the security
block and per-item media choices. The page uses the snapshot's `roomId` to
adopt a generated slug.

## `room:control`

### Wire shape

`{type: "room:control", roomId, payload}` where `payload` is one of two
shapes (`RoomControlPayload`, `#[serde(untagged)]`):

Structure shape (join and ticker):

```
{ roomId, state: { playlist, position: { playback }, revision, instanceId } }
```

Playback shape (playback mutations, seek preview, pointer):

```
{ generation, position: { playback }, updatedAt, serverWallNowMs, instanceId }
```

The two are told apart by their keys; the structure shape carries `state`, the
playback shape carries `generation` and `serverWallNowMs`.

### Ordering and room instance

Every frame of a room carries the room instance and the ordering counters:

- `instanceId` is a uuid (version 4), set once when the room is created and
  kept across renames. A room deleted and created again under the same slug
  gets a new one. It is the only identity of a room instance on the wire.
- `revision` (structure shape) is the live fence: every commit moves it, the
  durable and the ephemeral ones alike, so it orders the commits of one room.
  Presence and cursor updates move it too, but they change neither the playlist
  nor the generation, so they emit no structure frame.
- `generation` (playback shape) moves with every playback mutation.

Nodes do not share an ordering, so a frame can arrive after a newer one from
another node. The web client (`web/app/stores/control-clock.ts`) keeps the
highest `revision` and `generation` it applied, per instance, and drops any
older frame or snapshot. The instance changes only through a join reply: the
first `room:snapshot` after the socket's own join. A broadcast frame of another
instance is dropped, so a late frame of a deleted instance cannot move the page
back to it. A join reply of another instance replaces the clock. Until the first
join reply the clock holds no instance, and broadcast frames are dropped.

### Emitters

| Emitter | Shape | Recipients | Trigger |
| --- | --- | --- | --- |
| `inbound::join::announce_join` | structure | room (sender included) | every accepted join |
| `hub::ticker::ensure_started` loop | structure | room | cached playlist or generation differs from the last one announced (250 ms tick) |
| `inbound::playback::handle_playback` | playback | room | a playback command that changed state |
| `inbound::playback::handle_playback` (no-op branch) | playback | sender only | play/pause already in the requested state |
| `inbound::presence_media::handle_seek_preview` | playback | room | `seek:preview` accepted |
| `inbound::cursor_point::handle_cursor_point` | playback | room | `cursor:point` accepted |

The ticker suppresses the first `room:control` after it starts: the baseline is
the first cached playlist, and only a later playlist change emits (see
`crates/realtime/src/hub/ticker.rs`). Playlist edits (REST and socket) and the
resolver write-backs (resolve, resolve error, player item error, local-media
readiness) change the playlist, so the ticker emits the structure shape for
them within one 250 ms tick if the acting handler did not already publish it.
Playback commands publish their own frames. Presence and viewer preferences
move the live `revision` (every commit does) but not the playlist, so they
emit no structure frame. Clients order the structure shape by `revision`.

```mermaid
sequenceDiagram
    participant T as "hub ticker (250 ms)"
    participant C as "RoomCache"
    participant F as Fanout
    participant W as "room sockets"
    T->>C: get(room)
    alt playlist changed since the last announcement
        T->>F: FanoutEvent::room(room:control structure)
        F->>W: room:control
    end
    Note over T: also emits presence:batch every tick
```

### Client reaction

`store.onControl`:

1. `toRoomPlayback(message)`; unparsable frames are dropped.
2. `isStaleControl(controlClock, message)` — a frame whose `generation` or
   `revision` is below the applied clock is dropped
   (`control-clock.ts`).
3. Advance the clock (never backwards), store the playback block, parse the
   SponsorBlock skip state and the seek preview.
4. Another viewer's active preview shows the "<name> is seeking to m:ss"
   overlay for 5 s; an explicit `active: false` clears it.
5. `applyToPlayer(player)` → `decideSyncAction` → `player.applyActions`.
6. `useRoomFeed.onControl` additionally feeds `remotePointers.set(message.pointers)`.

## `presence:batch`

### Wire shape

`{type: "presence:batch", roomId, payload: {roomId, entries}}` with one entry
per participant:

```
{ userId, role, username, connectedAt,
  presence: { paused, loading, loadingSinceMs, error?, currentTimeMs, updatedAt,
              preferences: { itemId: {streamId?, textTrackId?, audioTrackId?, updatedAt} } } }
```

`presence` is `PresenceFields`, the same struct the snapshot flattens into each
participant.

### Emitters

| Emitter | Cadence | Trigger |
| --- | --- | --- |
| `hub::ticker::ensure_started` | every 250 ms (`PRESENCE_BATCH_INTERVAL_MS`) | the room has at least one member |
| `inbound::presence_media::handle_participant_update` | immediate | one accepted heartbeat |
| `hub::departure::note_participants_left` | immediate | a user's last socket left the room |
| `room::participant_kick::apply_kick` | immediate | REST kick removed a participant |

Entries are sorted by `(connectedAt, userId)` so the strip order is stable.
The client does not subscribe to a dedicated presence request; the batch is
room-wide.

### Client reaction

`store.onPresence` stores the entries and builds the Users strip
(`room-presence.ts`): name/role from the entry (snapshot participant as
fallback), paused/loading/error badges, position formatted as `m:ss` (`--:--`
when unknown), and `updatedAt` for staleness. `useBufferingWaitToast` reads the
playback `wait` block from `room:control`, not the batch.
