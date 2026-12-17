# Standalone player, embed and control pages

Source: `web/app/pages/Player.vue`, `web/app/pages/Embed.vue`,
`web/app/pages/Control.vue`, `web/app/components/room/ControlPanel.vue`.

These routes exist so a room can be watched or controlled outside the full room
page. Each opens its own `RoomSocket` with a `sessionKind` (`player`, `embed`,
`control`) and renders only what that surface needs.

| Route | Page | Socket kind | Role in the room |
| --- | --- | --- | --- |
| `/room/:id/player` | `Player.vue` | `player` | plays the current item, can send playback commands if owner/co-host |
| `/room/:id/embed` | `Embed.vue` | `embed` | same, plus the `?media=` link for the unsupported-media view |
| `/room/:id/control` | `Control.vue` | `control` | phone remote: play/pause, ±10 s, rate; no player element |

## Shared page behaviour

All three:

- Compute `roomId` from `route.params.id` (first element when it is an array).
- Register the same inbound frames in `onMounted`:
  `room:snapshot`, `room:control`, `session:capabilities`, `session:clock`,
  `room:error`, `room:join:rejected`. `Player` and `Embed` also register
  `session:clock` for the server clock estimate; `Control` uses it only for the
  clock display.
- Derive `canMutate = role === 'owner' || role === 'cohost'` from
  `session:capabilities`.
- Follow a slug rename: `useRoomRename({ routeName, router, socket })` in
  setup (`room:renamed` re-joins the new slug and replaces the route; `roomId`
  follows the route, so sends use the new id). Routes: `player`, `embed`,
  `control`.
- Close the socket in `onBeforeUnmount`.
- Track a `joinLogged` boolean so `logRoomJoin('accepted')` fires once per page
  life, on the first snapshot.

Identity: `Player` and `Control` first call `readHashIdentity()`
(`#uid=&secret=`, stripped from the address bar on read, used by the control URL
from `EmbedsPopover`). With a hash pair they connect with
`{roomId, userId, userSecret, sessionKind}`. Otherwise they await `fetchMe()`;
an anonymous session uses `ensureAnonymousIdentity()` (localStorage pair) and
passes it, a logged-in session connects with the session cookie only.
`Embed` never reads the hash: it always awaits `fetchMe()` and passes the
anonymous pair or nothing.

## `Player.vue`

Purpose: a bare full-window player for the room's current item.

Props/emits/exposes: none (route page). Children: `JoinPasswordPrompt`,
`RoomPlayer`.

State: `error` (string), `connected` (socket open), `needsPassword`,
`passwordInvalid`, `items: PlayerItem[] | null`, `playback: RoomPlayback | null`,
`role: RoomRole | null`, `playerRef: RoomPlayerApi | null`, `joinLogged`.

Computed:

- `currentSrc` — first item's `playableUrl ?? sourceUrl`, `''` when none.
- `isHls` — `/\.m3u8(?:[?#]|$)/i` on `currentSrc`.
- `roomRate` — `playback.playbackRate ?? 1`.
- `canMutate` — owner/co-host.

Functions:

- `applyControlToPlayer()` — `logSyncSkipped('no-player' | 'no-room-state')` when
  the player or room state is missing; otherwise reads `getLocalState()`
  (`logSyncSkipped('no-local-state')` when null), calls
  `decideSyncAction(local, roomState, serverNowEstimateMs(), getLastRttMs())`,
  logs the decision, and applies `decision.actions` when non-empty.
- `onSnapshot(message)` — clears the password gate and error; stores
  `message.playlist` as `items` (array or `[]`); logs the snapshot and the first
  accepted join; then after `nextTick` applies the room state to the player.
- `onControl(message)` — `toRoomPlayback(message)`; ignores invalid frames;
  stores `playback` and applies it.
- `onCapabilities(message)` — `role = toRoomRole(message)`.
- `onClock(message)` — if `serverNowMs` is a number, `observeServerNowMs` it.
- `onRoomError(message)` — sets `error` from `message.message` or "Room error.".
- `onJoinRejected(message)` — `reason = message.reason ?? message.code`; for
  `password_required` / `invalid_password` it opens the prompt
  (`passwordInvalid` only for the latter) and logs; otherwise logs the rejection
  and calls `onRoomError`.
- `onPasswordSubmit(password)` — clears `error`, `socket.retryJoin(password)`.
- `sendPlayback(type, positionMs?, inProgress = false)` — gated on `canMutate`;
  sends `{type, roomId}` plus `targetMs` for `playback:seek` or
  `currentTimeMs` for play/pause, plus `inProgress: true` when scrubbing.
- `onPlayerReady()` — applies the room state.
- `watch(currentSrc)` — after `nextTick` applies the room state (a new source
  needs the sync applied once loaded).

Lifecycle: `onMounted` sets `socket.onStatusChange` (`connected = status ===
'open'`), registers handlers (above), then connects as described.
`onBeforeUnmount` closes the socket.

Template: `JoinPasswordPrompt` when locked; else the error line; a "Connecting
to room..." line while not connected; `RoomPlayer` when `currentSrc !== ''` (events
`ready` → sync, `local-play`/`local-pause`/`local-seek`/`local-seek-progress` →
`sendPlayback`); "Nothing queued yet." once connected with nothing playable.

Network: WS `room:join`, `playback:play|pause|seek` (mutating roles only),
`GET /api/me` (when no hash identity).

## `Embed.vue`

Purpose: the embeddable player. Like `Player` plus: a `?media=` query used by the
`mediaUnsupported` view only, and no hash identity.

Props/emits/exposes: none. Children: `MediaUnsupportedView`,
`JoinPasswordPrompt`, `RoomPlayer`.

State: as `Player` plus `mediaUnsupported = ref(false)` and
`selfUid = ref<string | null>(null)`.

Computed:

- `seedMediaUrl` — `route.query.media` when it is a non-empty string, else null.
- `currentItem` — first item or null.
- `currentSrc`, `isHls`, `roomRate`, `canMutate` — as `Player`.
- `roomId` — from the route.

Functions:

- `applyControlToPlayer()` — identical to `Player`'s (skip logs, decide, apply).
- `onSnapshot` / `onControl` / `onCapabilities` / `onClock` — identical shape to
  `Player`.
- `onRoomError` — sets `error`.
- `onJoinRejected` — first checks `media_unsupported` / `media_url_unsupported`
  → `mediaUnsupported = true` and logs, leaving the page to render
  `MediaUnsupportedView`; then the password reasons as in `Player`; otherwise the
  error/ toast path (here `onRoomError`).
- `onPasswordSubmit` — clears `error`, `retryJoin`.
- `sendPlayback` — same as `Player` (gated on `canMutate`).
- `onPlayerReady` — applies the room state.
- `watch(currentSrc)` — applies after `nextTick`.

Lifecycle: registers the same handlers; `onMounted` awaits `fetchMe()`, then connects: anonymous →
`{roomId, userId, userSecret, sessionKind:'embed'}` and records
`selfUid`; logged in → `{roomId, sessionKind:'embed'}` and records the
session uid. `onBeforeUnmount` closes the socket.

Template: `MediaUnsupportedView :room-id :media-url="seedMediaUrl"` when
`mediaUnsupported`; otherwise the same layout as `Player`.

Network: WS `room:join`, playback sends,
`GET /api/me`.

Note: `Embed` registers the same six inbound frames as the other two pages
(snapshot, control, capabilities, clock, error, join-rejected) but never reads a
hash identity; the anonymous pair is always taken from `localStorage`.

## `Control.vue`

Purpose: the phone remote page — shows the room's clock and sends playback
commands; no video element.

Props/emits/exposes: none. Children: `ControlPanel` only.

Composables: `useIntervalFn` (500 ms display tick, started in `onMounted`),
`useConnectionToast`, `useRoomToast`, `useSession`, `readHashIdentity`,
`expectedTimeSec`, `observeServerNowMs`, `serverNowEstimateMs`, `toRoomPlayback`,
`toRoomRole`, `ensureAnonymousIdentity`, `RoomSocket`.

State: `playback`, `role`, `currentName` (`'Nothing queued'`), `nowMs`,
`joinLogged`.

Computed:

- `roomId` — route param.
- `canMutate` — owner/co-host.
- `positionSec` — 0 without playback; otherwise `expectedTimeSec` with the room's
  pause state, rate and anchor (`positionSec * 1000`, `serverNowMs`) evaluated at
  `serverNowEstimateMs() - (Date.now() - nowMs)`, clamped at ≥ 0. The 500 ms
  tick therefore advances the readout between `room:control` frames.
- `paused` — `playback?.paused ?? true`; `rate` — `?? 1`.

Functions:

- `onSnapshot(message)` — reads the flat `message.playlist`, first item's `name`
  or "Nothing queued", logs the snapshot (count, room) and the first accepted
  join.
- `onControl(message)` — `toRoomPlayback`; stores it.
- `onCapabilities(message)` — `role = toRoomRole(message)`.
- `onClock(message)` — observes `serverNowMs` for the clock estimate.
- `onRoomError(message)` — error toast "Room error" with `message.message`.
- `onJoinRejected(message)` — logs the rejection reason and shows the room error
  toast.
- `currentMs()` — `positionSec` in whole milliseconds, at least 0.
- `sendPlay()` — gated; `playback:play {currentTimeMs: currentMs()}`.
- `sendPause()` — gated; `playback:pause {currentTimeMs}`.
- `sendSeekBy(deltaSec)` — gated; `playback:seek {targetMs: max(0, currentMs +
  deltaSec*1000)}`.
- `sendRate(value)` — gated; `playback:rate {playbackRate: clamp(value, 0.25, 3)}`.

Lifecycle:

- `onMounted` — assigns `socket.onStatusChange = connectionToast.onStatus`;
  registers snapshot/control/capabilities/clock/error/join-rejected; resumes the
  display tick; connects with the hash identity when present, otherwise awaits
  `fetchMe()` and connects anonymously (with the pair) or with the session,
  `sessionKind: 'control'`.
- `onBeforeUnmount` — pauses the tick, disposes the connection and room toasts,
  closes the socket.

Template: header with "Controlling room", the room id, the current item name,
and a "View-only" badge when `!canMutate`; `ControlPanel` bound to `paused`,
`position-sec`, `playback-rate`, `can-mutate`, with events `play`/`pause`/
`seek-by`/`rate` → the senders above.

## `ControlPanel.vue`

Purpose: the compact remote UI. Dumb component: no store, no socket, no API.

Props: `paused: boolean`, `positionSec: number`, `playbackRate: number`,
`canMutate: boolean`. Emits: `play`, `pause`, `seek-by(deltaSec)`,
`rate(value)`. Exposes: nothing. Children: plain `<button>`s, no UI library.

Constants: `RATES = [0.5, 1, 1.25, 1.5, 2]`, `SEEK_STEP_SEC = 10`.

Computed: `toggleLabel` — `'Play'` / `'Pause'`.

Functions:

- `formatSec(total)` — floors and clamps at 0, renders `m:ss` with zero-padded
  seconds (no hours).
- `onToggle()` — returns without `canMutate`; emits `play` when paused, else
  `pause`.
- `onSeek(deltaSec)` — returns without `canMutate`; emits `seek-by`.
- `onRate(value)` — returns without `canMutate` or when the value is already the
  playback rate; emits `rate`.

Template: a status line (`position · rate× · paused|playing`, `aria-live="polite"`),
a three-button row (−10s / toggle / +10s, all disabled without `canMutate`), a
rate fieldset with one button per rate (`aria-pressed` and a highlighted class
for the current rate), and, without `canMutate`, "View-only: owner or co-host
role required to control playback.". Styling is a self-contained grey card
(`bg-gray-900`), independent of the app theme.

## Frame sequences

```mermaid
flowchart TB
    subgraph PlayerEmbed["Player.vue / Embed.vue"]
        peMain["main"] --> jp1["JoinPasswordPrompt"]
        peMain --> err1["error line / connecting line"]
        peMain --> rp["RoomPlayer"]
        emb["Embed only"] --> unsup["MediaUnsupportedView"]
    end
    subgraph ControlPage["Control.vue"]
        cpMain["main"] --> head["header (room, item, view-only)"]
        cpMain --> panel["ControlPanel"]
        panel --> sends["playback:play / pause / seek / rate"]
    end
```

```mermaid
sequenceDiagram
    participant P as "Player / Embed / Control"
    participant S as "RoomSocket"
    participant Srv as "server"
    P->>S: connect (sessionKind player|embed|control)
    S->>Srv: room:join
    Srv-->>S: session:capabilities (role)
    Srv-->>S: room:snapshot (playlist, playback)
    Srv-->>S: room:control (on every change)
    Srv-->>S: session:clock (~1/s)
    alt mutating role and local action
        P->>Srv: playback:play / pause / seek (Player, Embed)
        P->>Srv: playback:rate (Control only)
    end
```
