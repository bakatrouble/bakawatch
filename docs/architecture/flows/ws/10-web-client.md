# The web client: transport, handlers, and UI effects

Sources: `web/src/realtime/{ws,envelope,wire-types}.ts`,
`web/src/realtime/generated/client.ts` (generated),
`web/src/composables/{useRoomConnection,useRoomFeed,useRoomPlayback,usePlaylist,usePresenceReporter,useCursorPointer,useViewerMediaPreferences,useLocalShare,useLocalAbr,useRoomSecurity,useRoomErrorToast,useJoinPassword}.ts`,
`web/src/stores/{room,room-presence,room-pointers,room-seek-preview,control-clock,room-local-source}.ts`,
`web/src/pages/{Room,Player,Control,Embed}.vue`,
`web/src/player/{server-clock,sync,sponsorblock,cursor-point}.ts`.

The runtime transport and envelope details are also documented in
`docs/architecture/web/logic/realtime.md`; this file focuses on which message
changes which view.

## Transport

`RoomSocket` (`web/src/realtime/ws.ts`) wraps the generated
`BakawatchWebSocketAPIClient`. One instance per room surface.

- `connect(join)` copies the join input and opens the socket; the join is sent
  on every successful open (`sendJoin`), so a reconnect re-joins.
- `send(message)` stamps a fresh `requestId` (`crypto.randomUUID()`) and writes
  one JSON text frame; a caller-supplied `requestId` would win (spread order).
- `sendBinary(bytes)` is used only for `local-media:chunk`.
- `on(type, handler)` registers a handler; `'*'` receives every bridged type.
  The underlying generated client needs one listener per `type`, so `bridge`
  registers one per `KNOWN_SERVER_TYPES` entry at open time plus any extra
  subscribed string.
- Reconnect: exponential backoff `min(10 s, 500 ms * 2^attempt) * jitter`,
  skipped while `closed` or `joinRejected`.
- Inbound binary frames are dropped (`onBinary(() => {})`).
- Close codes are not inspected; any close of the current socket schedules a
  reconnect unless latched.

`KNOWN_SERVER_TYPES` (15): `room:snapshot`, `room:control`, `room:deleted`,
`room:renamed`, `room:kicked`, `room:join:rejected`, `room:admission:changed`,
`session:capabilities`, `session:clock`, `presence:batch`, `room:error`,
`playlist:preview:result`, `local-media:read`, `local-media:ready`,
`local-media:webrtc:signal`.

## Envelope handling

Server frames nest their fields under `payload`. `flattenMessage` deletes
`payload` and hoists its contents onto the frame, with three special cases:

- `payload.position.playback` / `payload.state.position.playback` /
  `payload.playback`: the playback block is merged flat and
  `timelineAnchorMs` becomes `positionMs`.
- `payload.state.structuralRevision` and `payload.state.playlist` are copied
  flat.
- `payload.security` and `payload.outcome` are merged flat *and* kept as
  nested objects.

`asKnownMessage` re-narrows only `room:join`, `room:snapshot`, `presence:batch`
and `room:error` to the generated union; every other frame stays a
`WireMessage`. Hand-written readers also use `unwrapPayload` (merge
`payload` over the frame) so they accept both nested and flat shapes.

## Frame path

```mermaid
flowchart LR
    A["text frame"] --> B["generated client dispatch by type"]
    B --> C["RoomSocket bridge listener"]
    C --> D["flattenMessage"]
    D --> E["asKnownMessage"]
    E --> F["RoomSocket.dispatch"]
    F --> G["handlers for the type"]
    F --> H["handlers for star"]
    G --> I["store action or composable"]
    I --> J["refs and computeds"]
    J --> K["Vue components"]
```

## Handler registry

| Subscription site | Types |
| --- | --- |
| `useRoomConnection.bind` (room page) | `room:snapshot`, `room:control`, `presence:batch`, `session:capabilities`, `session:clock`, `room:deleted`, `room:renamed`, `room:kicked`, `room:join:rejected` |
| `useRoomSecurity` | `room:snapshot`, `room:admission:changed`, `room:error` |
| `useRoomErrorToast` | `room:error` |
| `usePlaylist` | `playlist:preview:result`, `room:error` |
| `useViewerMediaPreferences` | `room:snapshot` |
| `useLocalShare` | `local-media:read` |
| `Player.vue`, `Control.vue`, `Embed.vue` | `room:snapshot`, `room:control`, `session:capabilities`, `session:clock`, `room:error`, `room:join:rejected` |

`RoomSocket` supports any number of handlers per type, so the room page and
`useRoomSecurity`/`usePlaylist` each see their own copies of a frame.

## Frame → state → UI

| Frame | Handler | State written | UI effect |
| --- | --- | --- | --- |
| `room:snapshot` | `useRoomConnection.handleSnapshot` → `useRoomFeed.onSnapshot` → `room.onSnapshot` | `snapshotItems`, `actionLogEntries`, `participantInfo`, `seekerNames`, `youtubeIframe`, `youtubeIframeOverride`, `displayName`, `sponsorSettings`, `sponsor`, `controlClock` (baseline); `viewerCapability` via `useRoomSecurity`/`useViewerMediaPreferences` | playlist panel rows, current item/source, header name, Users strip names, action log tab, SponsorBlock overlays, room id adoption (URL) |
| `room:control` | `useRoomConnection` → `feed.onControl` → `room.onControl` | `playback`, `sponsor`, seek preview overlay, `controlClock`; `remotePointers` | player play/pause/seek/rate corrections, sponsor skip toasts, "<name> is seeking to m:ss" overlay, remote pointer markers |
| `presence:batch` | `feed.onPresence` → `room.onPresence` | `presenceEntries`, `presenceCount`, `presenceLines` | Users strip (state badges, positions, staleness) |
| `session:capabilities` | `useRoomConnection.onCapabilities` → `room.onCapabilities` | `role`, `room.isOwner`, `viewerCapability` | which controls are enabled (`canMutate`, `isOwner`, `canSettings`, `canDelete`), local-file source URLs |
| `session:clock` | `feed.onClock` | server-clock offset (module level), then `applyToPlayer` | drift correction once per tick |
| `room:error` | `useRoomErrorToast`, plus `usePlaylist`/`useRoomSecurity` pending-request attribution | toasts / inline error text | "Room error" toast, preview/settings inline errors, `room_not_found` leave hook |
| `room:deleted` | `useRoomConnection.handleRoomDeleted` | — | toast + navigate `/` |
| `room:renamed` | `useRoomConnection.onSocketRenamed` | `socket.joinInput`, room ref | re-join new slug + URL replace |
| `room:kicked` | `useRoomConnection.handleRoomKicked` | — | toast + navigate `/` |
| `room:join:rejected` | `useJoinPassword.onJoinRejected` | `needsPassword`, `passwordInvalid`, error text | password prompt or inline rejection text |
| `room:admission:changed` | `useRoomSecurity.onAdmissionChanged` | `security` | settings form (password gate, default role) |
| `playlist:preview:result` | `usePlaylist.onPreviewResult` | `preview`, `previewPending` | import dialog entries |
| `local-media:read` | `useLocalShare.answerRead` | — | sends `local-media:chunk` (no UI) |
| `local-media:ready` | (none) | — | — |
| `local-media:webrtc:signal` | (none) | — | — |

## Sender map

| C2S type | Web sender | Client-side gate |
| --- | --- | --- |
| `room:join` | `RoomSocket.sendJoin` (connect, retryJoin, rejoin) | — |
| `room:delete` | none (REST `DELETE /api/rooms/{id}`) | — |
| `playback:play` | `useRoomPlayback.sendPlayback`, `Control.vue sendPlay` | `canSend()` / `canMutate` |
| `playback:pause` | `useRoomPlayback.sendPlayback`, `Control.vue sendPause` | same |
| `playback:seek` | `useRoomPlayback.sendPlayback` (Room page), `Control.vue sendSeekBy` | same |
| `playback:rate` | `Control.vue sendRate` | `canMutate` |
| `playback:loop:video` | none | — |
| `sponsorblock:cancel` | `useRoomPlayback.sendSponsorCommand` ← `useSponsorBlockToasts` | `canSend()` |
| `sponsorblock:undo` | same | `canSend()` |
| `playlist:select` | none (removed on purpose) | — |
| `playlist:advance` | `usePlaylist.advanceItem` (skip), `useRoomPlayback.sendAdvanceEnded` (ended) | skip: caller gated by panel; ended: connected + snapshot |
| `playlist:item:error` | `useRoomPlayback.sendItemError` (owner or moderator; player failure after its retry) | `canMutate` |
| `playlist:item:duration` | `useRoomPlayback.sendItemDuration` (current item without a known duration, once per item) | `canMutate` |
| `playlist:item:title` | `useRoomPlayback.sendItemTitle` (YouTube IFrame title, once per item) | `canMutate` |
| `playlist:preview` | `usePlaylist.requestPreview` | connected (send returns false otherwise) |
| `participant:update` | `usePresenceReporter` | joined + `canSend()` |
| `seek:preview` | `useRoomPlayback.sendSeekPreview` ← Room page `@seek-preview` | `canSend()` + connected + snapshot |
| `cursor:point` | `useRoomPlayback.sendCursorPoint` ← `useCursorPointer` | connected + snapshot |
| `viewer:media:preferences` | `useViewerMediaPreferences` (`chooseStream`, `chooseCaption`, `chooseAudio`) | `canSend()` |
| `local-media:chunk` | `useLocalShare.answerRead` | — |
| `local-media:ready` | `useLocalShare.shareFile`, `useLocalAbr.shareVariantFile` | — |
| `local-media:abr:publish` | `useLocalAbr.pickAndShareAbr` | — |
| `viewer:remint` | none | — |
| `local-media:webrtc:signal` | none | — |

Client-side gates are stricter than the server's in two places:
`participant:update` and `viewer:media:preferences` are only sent by
owner/moderator tabs (the server would accept `participant:update` from a guest
and rejects `viewer:media:preferences` from a guest); `seek:preview` is
mutate-only on both sides.

## Messages with no consumer

- `local-media:ready` (the ABR stored reply): bridged, never subscribed. The
  provider's own `local-media:ready` C2S announcement is the only direction the
  web uses.
- `local-media:webrtc:signal` (the forwarded signal): bridged, never
  subscribed; no web sender either, so the P2P path is not implemented in this
  client.

Every other S2C type has at least one subscriber (page-level or composable).
`room:renamed` and `room:kicked` are handled on the room page only; the
`Player`, `Control` and `Embed` surfaces ignore them and rely on the socket
closing.

## Surfaces other than the room page

`Player.vue`, `Control.vue` and `Embed.vue` each create a `RoomSocket` with
`sessionKind: 'player'` / `'control'` / `'embed'` and handle the same core set
(`room:snapshot`, `room:control`, `session:capabilities`, `session:clock`,
`room:error`, `room:join:rejected`). All three send the playback commands from
their own player events (Control also sends the rate); each call is gated on the
page's own `canMutate`. None of the three handles `presence:batch`,
`room:deleted`, `room:renamed` or `room:kicked`.
