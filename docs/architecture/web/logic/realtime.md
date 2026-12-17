# Realtime layer

Source files:

- `web/app/realtime/ws.ts` — `RoomSocket`: transport, reconnect loop, join
  protocol, handler registry.
- `web/app/realtime/envelope.ts` — frame flattening and narrowing.
- `web/app/realtime/wire-types.ts` — wire types derived from the generated client.
- `web/app/realtime/generated/client.ts` (generated, not documented line by
  line) — `BakawatchWebSocketAPIClient`, the `ClientMessage` / `ServerMessage`
  unions, `ServerMessageType`, `CHANNEL_PATH`, `defaultSocketUrl`.

The socket endpoint is `GET /api/ws` (`CHANNEL_PATH = '/api/ws'`). Every frame is
a flat JSON envelope `{type, requestId?, sourceUserId?, ...fields}`, though
server frames may arrive with their fields nested under `payload` (see
"Envelope flattening").

## `RoomSocket` overview

One `RoomSocket` instance is created per room page (the room page calls
`connect` on mount and `close` on unmount; see
[composables-room.md](composables-room.md)). It owns:

- the generated `BakawatchWebSocketAPIClient` (`private client`),
- the reconnect loop (timer, attempt counter, two latches: `closed`,
  `joinRejected`, `roomGone`),
- the `room:join` payload (`joinInput`), re-sent on every successful re-open,
- a handler registry (`handlers`: type → `Set<MessageHandler>`), where `'*'`
  is a wildcard subscription,
- a status broadcast (`status` + `onStatusChange` callback).

### Exported types

| Symbol | Definition |
| --- | --- |
| `WireMessage` | `{ type: string; requestId?: string \| null; sourceUserId?: string \| null; [field: string]: unknown }` — the in-process frame shape after parsing and flattening. |
| `SocketStatus` | `'connecting' \| 'open' \| 'reconnecting' \| 'closed'`. |
| `RoomJoinInput` | Join fields: `roomId` (required: the room to join), `userId?`, `userSecret?`, `username?`, `joinPassword?`, `sessionKind?: 'room' \| 'player' \| 'control' \| 'embed'`. `joinPassword` is memory-only. |
| `MessageHandler` | `(message: WireMessage) => void`. |
| `Unsubscribe` | `() => void`. |

### Module constants

| Name | Value | Use |
| --- | --- | --- |
| `RECONNECT_BASE_MS` | `500` | Backoff base. |
| `RECONNECT_MAX_MS` | `10_000` | Backoff ceiling. |
| `KNOWN_SERVER_TYPES` | 14 strings | Runtime copy of `ServerMessageType`, typed as `readonly ServerMessageType[]` so a renamed wire type fails the build. Contents: `room:snapshot`, `room:control`, `room:deleted`, `room:renamed`, `room:kicked`, `room:join:rejected`, `room:admission:changed`, `session:capabilities`, `session:clock`, `presence:batch`, `room:error`, `playlist:preview:result`, `local-media:read`, `local-media:ready`. |

### Identity helpers

The pair lives in `web/packages/api/src/realtime/anonymous-identity.ts` and is
re-exported from `ws.ts`. It is held in module memory for one page load and is
never written to browser storage (no localStorage, no sessionStorage).

| Symbol | Purpose | Inputs | Output | Side effects |
| --- | --- | --- | --- | --- |
| `ensureAnonymousIdentity()` | Return this page load's anonymous identity, creating it on first use. | — | `{ uid: string; secret: string }` (a copy) | Module state only. `uid` comes from `crypto.randomUUID()`, `secret` from `randomSecret()`. |
| `readAnonymousIdentity()` | Read the pair without creating one. Used by REST rooms/playlist calls when the socket never joined anonymously (logged-in callers have no pair and use the session cookie). | — | `{ uid, secret } \| null` (a copy) | Module state only. |
| `randomSecret()` (internal) | 24 random bytes → base64url without padding. | — | `string` | `crypto.getRandomValues`. |

Tradeoff (why memory only): the secret is the ownership proof. The server
stores only an argon2 hash of it per room (`store_join.rs`), and an anonymous
room is owned by its `userId` (`create.rs`). A reload mints a new pair, so an
anonymous owner loses control of rooms created in the previous page load.
Owned anonymous rooms are not reachable from a reloaded page. Copies handed to
Player/Control tabs travel only in the URL hash, which the page strips on read.
Restoring persistence safely needs a server-set httpOnly cookie carrying the
identity, which is not implemented.
| `backoffDelayMs(attempt)` (internal) | Exponential backoff with jitter: `min(10_000, 500 * 2**attempt) * (0.8 + Math.random() * 0.4)`. | `attempt: number` (0-based) | `number` (ms, fractional) | `Math.random()`. |

The identity pair travels **inside** the `room:join` body and inside REST bodies
that accept an `identity` object. It is never put in a query string. The
`/control` link carries the pair in the URL fragment (stripped from the address
bar on load), and the fragment is not sent to the server. The viewer capability
for local media does put the user id (not the secret) in a query string as
`uid`, next to `vt` (see `web/app/stores/room-local-source.ts` and
`controlUrl.ts` in [composables-misc.md](composables-misc.md)).

## Public method reference

### `connect(join: RoomJoinInput): void`

Resets `closed = false`, clears the `joinRejected` latch, stores a shallow copy of
`join` in `joinInput`, and calls `open()`.

### `send(message: Record<string, unknown> & { type: string }): boolean`

Builds `{ requestId: newRequestId(), ...message }` (a caller-supplied
`requestId` wins because it is spread after the generated one), serialises via
`client.send`. Returns `false` when the client is absent/not open or `send`
throws; `true` otherwise. Side effect: one JSON text frame over the socket.

### `sendBinary(bytes: Uint8Array<ArrayBuffer>): boolean`

Raw binary frame, used by the local-media chunk fast path. Returns `false` when
not open or on a throw.

### `on(type: string, handler: MessageHandler): Unsubscribe`

Adds the handler to `handlers[type]` and, when a client exists, bridges the
underlying generated client for that type (or for every type in
`KNOWN_SERVER_TYPES` when `type === '*'`). The returned function removes only
this handler; the bridge stays. Registering the same handler twice is a no-op
for the set but still returns a remover.

### `close(): void`

Sets `closed = true`, clears the reconnect timer, publishes `'closed'`, closes
and forgets the client. No close code or reason is passed.

### `retryJoin(joinPassword: string): boolean`

Used after a join rejection. Clears `joinRejected`, replaces `joinInput` with the
same fields plus `joinPassword`, then:
- if the client is open: sends `room:join` now and returns `true`;
- otherwise calls `open()` (which re-opens and sends the stored join on success)
  and returns `true`.

Returns `false` only when no `joinInput` exists.

### `rejoin(roomId: string): void`

Used after `room:renamed`. Replaces `joinInput.roomId` so later reconnects use the
new slug, and, when the client is open, sends `room:join` immediately (the server
answers with a fresh `room:snapshot`). No-op when no `joinInput` exists. It does
**not** change the URL; the caller does that. A join is never a create: the
renamed slug is live, so the join joins it.

A rejoin under a different id also **retires** the room it left: its id joins
`leftRoomIds`. Frames still in flight for that id can arrive on this socket
before or after the new room's snapshot (the server fans presence out late), so
`dispatch` drops every frame whose `roomId` is in `leftRoomIds` (presence,
control, capabilities, playlist answers, a late `room:snapshot`). Rejoining an id
removes it from the set; `connect()` clears the set. A rejoin under the same id
retires nothing.

### Fields

| Field | Type | Meaning |
| --- | --- | --- |
| `status` | `SocketStatus` | Current status; starts as `'connecting'` before any `connect()`. |
| `onStatusChange` | `((status: SocketStatus) => void) \| null` | Single listener, overwritten by the page (see `useRoomConnection`). |

### Private members

| Member | Purpose |
| --- | --- |
| `client` | The current generated client, `null` while disconnected. |
| `bridged` | Types already bridged on the current client (cleared on each `open`). |
| `handlers` | `Map<string, Set<MessageHandler>>`, including the `'*'` key. |
| `joinInput` | Last join payload; copied on `connect`/`retryJoin`/`rejoin`. |
| `reconnectTimer` | `window.setTimeout` id or `null`. |
| `attempts` | Consecutive failed opens; reset to `0` on a successful open. Also selects `'connecting'` vs `'reconnecting'` in `open()`. |
| `closed` | Set by `close()`; suppresses reconnect and the connect callbacks. |
| `joinRejected` | Set when a `room:join:rejected` frame with a non-empty marker arrives; suppresses reconnect until a snapshot/capabilities frame or `retryJoin`/`connect` clears it. |
| `roomGone` | Set by a `room:deleted` frame; cleared only by `connect()`. Suppresses every reconnect, so a deleted room is never re-joined. A join naming a missing room is refused (`room_not_found`) and creates nothing. |

### Private method reference

| Method | Purpose | Side effects |
| --- | --- | --- |
| `setStatus(status)` | Assigns `status`, calls `onStatusChange`, and logs `logSocketStatus` **unless** the status is `'reconnecting'` (the reconnect path logs attempts itself). | Telemetry (`socket.status`). |
| `open()` | Clears the timer; publishes `'connecting'` when `attempts === 0` else `'reconnecting'`; constructs a new `BakawatchWebSocketAPIClient`; bridges every `KNOWN_SERVER_TYPES` entry plus every non-`'*'` subscribed type; drops binary frames (`onBinary(() => {})`); installs `onClose`; starts `client.connect()`. On success: if this client is still current and not closed → `attempts = 0`, publish `'open'`, `sendJoin(joinInput)`. On failure: if still current → forget the client, `scheduleReconnect()`. | New WebSocket, listeners, telemetry, `room:join` frame. |
| `bridge(client, type)` | Registers one generated-client listener for `type` (once per client, tracked in `bridged`) that runs `dispatch(asKnownMessage(flattenMessage(message)))`. | Adds a listener. |
| `scheduleReconnect()` | No-op when `closed`, `joinRejected` or `roomGone`. Computes `backoffDelayMs(attempts)`, logs `logReconnectAttempt(attempts + 1, delay)`, increments `attempts`, publishes `'reconnecting'`, arms a `setTimeout` that calls `open()` when still not closed/rejected/room-gone. | Timer, telemetry. |
| `sendJoin(join)` | Builds the `room:join` envelope: always `type`, a fresh `requestId`, `roomId` (trimmed, always sent), `sessionKind` (default `'room'`), and the anonymous pair, `username` and `joinPassword` when set. A join never creates a room. | `join: RoomJoinInput` | `void` | No-op while the socket is not open. |
| `dispatch(message)` | Latch bookkeeping, then fan-out: `handlers[message.type]` then `handlers['*']`. Bookkeeping: (`0`) on `room:deleted` → `roomGone = true`; (`a`) on `room:snapshot` or `session:capabilities` → `joinRejected = false`; (`b`) on `room:join:rejected` or `room:error` with a non-empty string `code`/`reason` → `joinRejected = (type === 'room:join:rejected')`. So a `room:error` clears the latch rather than setting it. | Calls handlers synchronously. |
| `clearReconnectTimer()` | Clears and nulls `reconnectTimer`. | — |

## Connection state machine

`SocketStatus` has four values. `connecting` and `reconnecting` both end in an
open or a close; nothing else forces a transition except `close()`.

```mermaid
stateDiagram-v2
    [*] --> connecting: connect()
    connecting --> open: client.connect resolves
    connecting --> reconnecting: connect rejects or socket closes
    open --> reconnecting: socket closes while current
    reconnecting --> open: timer fires then connect resolves
    reconnecting --> reconnecting: connect rejects or socket closes
    open --> closed: close()
    connecting --> closed: close()
    reconnecting --> closed: close()
    closed --> connecting: connect() again
```

Notes that the diagram cannot show:

- `open()` publishes `connecting` only while `attempts === 0`; every retry
  publishes `reconnecting`, including the first re-open after a drop.
- `scheduleReconnect` returns early when `closed`, `joinRejected` or `roomGone`. A rejected
  join therefore leaves the status at its last value (usually `open`) and the
  socket stays connected — the page shows the password prompt instead.
- A successful `room:snapshot` or `session:capabilities` clears `joinRejected`,
  so later disconnects reconnect again (keeping a retried join password, which
  stays in `joinInput`).
- Stale callbacks are ignored by identity checks: a `connect()` promise or
  `onClose` from a client that is no longer `this.client` does nothing, and a
  late success calls `client.close()`.

### Reconnect backoff

```mermaid
flowchart TD
    A["socket closes / connect rejects"] --> B{"client still current and not closed?"}
    B -- no --> Z["ignore"]
    B -- yes --> C["client = null"]
    C --> D{"closed, joinRejected or roomGone?"}
    D -- yes --> Z
    D -- no --> E["delay = min(10000, 500 * 2^attempts) * (0.8 + rand*0.4)"]
    E --> F["logReconnectAttempt(attempts+1, delay)"]
    F --> G["attempts += 1; status = reconnecting"]
    G --> H["setTimeout(delay)"]
    H --> I{"still not closed / rejected?"}
    I -- no --> Z
    I -- yes --> J["open()"]
    J --> K{"connect resolves?"}
    K -- yes --> L["attempts = 0; status = open; sendJoin"]
    K -- no --> D
```

### Close codes

`RoomSocket` never inspects the WebSocket close code or reason. The generated
client's `onClose` listeners receive the `CloseEvent`, but `RoomSocket`'s
listener ignores it: any close of the current socket schedules a reconnect
(unless `closed`/`joinRejected`/`roomGone`). `BakawatchWebSocketAPIClient.close(code?,
reason?)` accepts a code/reason, but `RoomSocket.close()` calls it with no
arguments. There is therefore no code-based handling (no "do not reconnect on
1008/4001" logic) in the frontend.

## Envelope flattening

Server-to-client (`S2C`) frames are typed with their fields nested under
`payload`. Hand-written code reads flat fields, so `flattenMessage` hoists
nested values one (sometimes two) levels and `asKnownMessage` re-narrows a few
frame types to the generated union. `newRequestId()` supplies `requestId` values
for outgoing frames.

### `envelope.ts` exports

| Symbol | Purpose | Inputs | Output | Side effects |
| --- | --- | --- | --- | --- |
| `newRequestId()` | Idempotency/dedupe id for client frames. | — | `string` (`crypto.randomUUID()`) | Uses the crypto RNG. |
| `flattenMessage(message)` | Hoist `payload` content onto the frame. | `WireMessage` | new `WireMessage` (input untouched) | None. |
| `asKnownMessage(message)` | Cast frames whose generated type is fully known (`room:join`, `room:snapshot`, `presence:batch`, `room:error`) to `ServerMessage`; every other type passes through structurally. | `WireMessage` | `ServerMessage \| WireMessage` | None. |
| `isRecord(value)` (internal) | `typeof value === 'object' && value !== null && !Array.isArray(value)`. | `unknown` | type guard | None. |

### `flattenMessage` algorithm, in order

1. If `message.payload` is not a plain object → return the message unchanged.
2. `flat = {...message}`, delete `flat.payload`. Explicit top-level keys win
   over every nested value from here on.
3. Build an ordered `candidates` list:
   1. `payload.position` (if object), then `payload.position.playback` (if
      object);
   2. `payload.state.position` (if object), then `payload.state.position.playback`
      (if object);
   3. `payload.playback` (if object).
4. While visiting each `playback` object: if `flat.positionMs` and
   `flat.positionSec` are both `undefined` and the object has a numeric
   `timelineAnchorMs`, set `flat.positionMs = timelineAnchorMs`.
5. From `payload.state` (if object): copy `state.revision` to
   `flat.revision`, `state.instanceId` to `flat.instanceId` and
   `state.playlist` to `flat.playlist` when those
   flat keys are still absent.
6. Merge each candidate record in list order; a key is copied only when it is
   not already in `flat`.
7. Merge the remaining `payload` entries, skipping `playback`, `position`,
   `state` (already handled) and any key already present.
8. `payload.security` (object): merge its entries flat (absent ones only), then
   keep the whole object as `flat.security` when that key is still absent — the
   dedicated reader keeps the nested copy and old flat readers keep working.
9. `payload.outcome` (object): copy whole to `flat.outcome` when absent.

Consequences worth knowing:

- `room:control` arrives in two shapes (rooms/playlist/state change vs.
  position/generation heartbeat); both end up with `positionMs`,
  `revision`, `generation`, `paused`, `playbackRate` and the
  `sponsor`/`seekPreview`/`pointers`/`wait` extras flat.
- `presence:batch` keeps `payload.entries` because `entries` is copied in step 7
  (key `entries` absent on the frame). `room:snapshot` gets `participants`,
  `actionLog`, `roomSecurity`, `displayName`, `youtubeIframe`, `sponsorBlock`,
  `playlist`, `revision` flat.
- Because the `position` candidate is merged before `payload.playback`, the key
  `playback` itself can be copied from `payload.position` (it contains the
  playback block). Readers use the flattened fields, not `frame.playback`.

### Frame path from socket to store

```mermaid
flowchart LR
    A["text frame on WebSocket"] --> B["BakawatchWebSocketAPIClient.dispatch"]
    B --> C["JSON.parse"]
    C --> D{"typeof message.type === string?"}
    D -- no --> X["dropped"]
    D -- yes --> E["messageListeners.get(type)"]
    E --> F["RoomSocket.bridge listener"]
    F --> G["flattenMessage"]
    G --> H["asKnownMessage"]
    H --> I["RoomSocket.dispatch"]
    I --> J["latch bookkeeping"]
    J --> K["handlers.set(type)"]
    J --> L["handlers.set('*')"]
    K --> M["store action, e.g. room.onControl"]
    M --> N["refs / computeds"]
    N --> O["Vue components"]
```

The handlers that end in store actions are registered in
`web/app/composables/useRoomConnection.ts` (`socket.on('room:control',
bindings.feed.onControl)` etc.) and `useRoomFeed.ts` forwards them to the room
store. Several composables subscribe independently to the same socket:
`usePlaylist` (`playlist:preview:result`, `room:error`), `useRoomSecurity`
(`room:snapshot`, `room:admission:changed`, `room:error`),
`useRoomErrorToast` (`room:error`), `useLocalShare` (`local-media:read`),
`useViewerMediaPreferences` (`room:snapshot`). `RoomSocket` supports any number
of handlers per type.

Binary frames are dropped by `RoomSocket` (`onBinary(() => {})`): the room
protocol has no inbound binary frames. Outbound binary is only used for
`local-media:chunk`.

## `wire-types.ts`

| Symbol | Definition | Why it exists |
| --- | --- | --- |
| `RoomRole` | `'owner' \| 'cohost' \| 'guest'` | Declared locally, not derived: roles also change over `PUT /api/rooms/{id}/participants/{userId}/role`. |
| `PresenceEntry` | `PresenceBatchMessage['payload']['entries'][number]` | The generated template inlines enum/object schemas, so the entry shape is derived from the message that contains it. |
| `PresenceBatchBody` | `PresenceBatchMessage['payload']` | Same reason; used by the room store's `onPresence`. |

## Generated client surface used by the hand-written code

From `web/app/realtime/generated/client.ts`:

- `BakawatchWebSocketAPIClient` — constructor `(url = defaultSocketUrl())`;
  `connect(): Promise<void>` (rejects on the first error event), `close(code?,
  reason?)`, `get isOpen`, `send(ClientMessage)` (throws when not open),
  `sendBinary(BufferSource)`, `on(type, handler): () => void`, `onBinary`,
  `onClose`, `onError`, `binaryType = 'arraybuffer'`. `dispatch` ignores
  non-string frames and frames without a string `type`; JSON parse errors are
  not caught.
- `ClientMessage` union (19 messages): `cursor:point`, `room:join`,
  `local-media:chunk`, `local-media:ready`, `viewer:remint`,
  `playlist:preview`, `participant:update`, `seek:preview`,
  `viewer:media:preferences`, `playlist:advance`, `playlist:item:error`,
  `playlist:item:duration`, `playlist:item:title`, `playback:play`,
  `playback:pause`, `playback:seek`, `playback:rate`, `sponsorblock:cancel`,
  `sponsorblock:undo`.
- `ServerMessage` union (13 messages) and `ServerMessageType` /
  `ServerMessageOf<T>`.
- `CHANNEL_PATH = '/api/ws'`; `defaultSocketUrl()` builds `ws://` or `wss://`
  from `location`, falling back to `ws://127.0.0.1:3000/api/ws` when `location`
  is undefined.

Message field details (bounds, optionality, wire names) live in the generated
file's doc comments and are not repeated here. Two frontend-relevant facts from
those comments: `playback:seek.inProgress` marks a scrub report that moves the
room position without writing an action-log entry, and `playlist:advance.reason`
is `'skip'` (mutators only) or `'ended'` (any joined member).
