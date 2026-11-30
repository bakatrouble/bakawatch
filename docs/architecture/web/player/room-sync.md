# Room player synchronisation

Files: `web/app/components/player/room/useRoomPlayerSync.ts` (302 lines),
`web/app/components/player/room/useRoomPlayerMediaEvents.ts` (231 lines).

These two composables split the room player's non-visual behaviour:

- `useRoomPlayerSync` owns the mutable guard state (echo, seek lockout, scrub, buffering,
  error), telemetry wrappers, and the adapter that turns a `VideoJsPlayerApi` into a
  `RoomPlayerApi`.
- `useRoomPlayerMediaEvents` translates the Video.js element's DOM events into room
  emissions, consulting the guard state and mutating it through the accessors
  `useRoomPlayerSync` returns.

`RoomPlayer.vue` creates `sync` first, then passes it into `useRoomPlayerMediaEvents`.

## `useRoomPlayerSync.ts`

```ts
export interface RoomPlayerSyncOptions {
    player: () => VideoJsPlayerApi | null;
    roomId: () => string | null;
    itemId: () => string | null;
    emit: RoomPlayerEmits;
}
```

Timing constants local to the file:

| Constant | Value | Meaning |
| --- | --- | --- |
| `SEEK_PREVIEW_THROTTLE_MS` | 200 | One `seek-preview(active: true)` per window |
| `SEEK_PROGRESS_THROTTLE_MS` | 250 | One `local-seek-progress` per window (comment ties this to the server's `playback:seek` rate-limit budget) |
| `SEEK_END_DEBOUNCE_MS` | 250 | Delay before `seek-preview(false, null)` |

`REMOTE_SEEK_LOCKOUT_MS` (750 ms) is imported from `web/app/player/sync.ts` and used for
three different windows: echo validity, seek guard, and the YouTube `suppressUntil`.

### Internal state

| Variable | Type | Meaning | Cleared by |
| --- | --- | --- | --- |
| `echoKind` | `RoomPlayerEcho \| null` | The play/pause just applied from the room | `takeEcho` |
| `echoUntil` | `number` | Expiry of that echo (`now + 750 ms`) | – |
| `buffering` | `boolean` | Stall state reported to presence | `setBuffering(false)` |
| `mediaError` | `string \| null` | Error text reported to presence | `setMediaError(null)` |
| `lastPreviewSentAt` | `number` | Preview throttle clock | `scheduleSeekEnd` timer |
| `lastLocalSeekAt` | `number` | Seek-progress throttle clock | – |
| `seekGuardUntil` | `number` | Remote seeks are ignored until this time | time |
| `remoteSeekPending` | `boolean` | A remote seek was applied; its `seeked` is expected | `consumeRemoteSeek` |
| `scrubSeekPending` | `boolean` | A seek happened while the slider was held | `clearScrubSeek` |
| `seekEndTimer` | `number \| null` | Pending preview-end timeout | timer / unmount |

### Functions

| Function | Purpose | Inputs / returns | Side effects |
| --- | --- | --- | --- |
| `logTransition(transition, timeSec, mediaErrorCode?)` | Adds the page's room slug and forwards | `PlayerTransition` | `logPlayerTransition` telemetry |
| `takeEcho(kind)` | Consume a matching, unexpired echo | `kind` → `boolean` | Clears `echoKind` unconditionally (also when the kind differs) |
| `markEcho(kind)` | Mark the next `kind` event as an echo | `kind` | Sets `echoKind`, `echoUntil = now + 750` |
| `mediaElement()` | The provider's inner `HTMLVideoElement` | → element or null | none |
| `readTimeSec()` | `player.currentTimeSec()` | → seconds (0 when null) | none |
| `consumeRemoteSeek()` | Was this `seeked` caused by a remote seek? | → `boolean` | Clears `remoteSeekPending` |
| `isRemoteSeekPending()` | Peek without consuming | → `boolean` | none |
| `guardSeeks()` | Hold remote seeks back for 750 ms | – | Sets `seekGuardUntil` |
| `isScrubSeekPending()` / `markScrubSeek()` / `clearScrubSeek()` | Scrub bookkeeping | – | Mutates the flag |
| `takeSeekProgressSlot(now)` | Throttle gate for `local-seek-progress` | `now` → `boolean` | Sets `lastLocalSeekAt` when granted |
| `takeSeekPreviewSlot(now)` | Throttle gate for `seek-preview` | `now` → `boolean` | Sets `lastPreviewSentAt` when granted |
| `scheduleSeekEnd()` | Debounced preview end | – | `window.setTimeout` 250 ms → `emit('seek-preview', false, null)` and resets the preview clock |
| `isBuffering()` / `setBuffering(v)` | Stall flag | – | none |
| `getMediaError()` / `setMediaError(v)` | Presence error text | – | none |
| `noteStall()` | One buffer event per stall | – | On the first call of a stall: `logTransition('loading-start')` + `logBufferEvent(itemId, roomId)`; always sets `buffering = true` and emits `presence-change` |
| `describeError()` | Human error string from `media.error` | → `string` | none |
| `applyToHandle(handle, actions)` | Apply the correction list to the Video.js handle | `actions` | Player commands, `playerLog('remote', ...)`, echo/seek flags |
| `localStateOf(handle)` | `LocalPlayback` snapshot | → snapshot or null when time is not finite | none |
| `presenceStateOf(handle)` | `PresenceSnapshot` | → snapshot or null | none |
| `mediaElementOf(handle)` | Element with an `instanceof HTMLVideoElement` check | → element or null | none |
| `videoJsApi(handle)` | Adapts the Video.js handle to `RoomPlayerApi` | `handle` → `RoomPlayerApi` | none (wraps the functions above) |

Cleanup: `onUnmounted` clears `seekEndTimer`.

Return value:

```ts
{
    logTransition, takeEcho, markEcho, mediaElement, readTimeSec,
    consumeRemoteSeek, isRemoteSeekPending, guardSeeks, isScrubSeekPending,
    markScrubSeek, clearScrubSeek, takeSeekProgressSlot, takeSeekPreviewSlot,
    scheduleSeekEnd, isBuffering, setBuffering, getMediaError, setMediaError,
    noteStall, describeError, videoJsApi,
}
```

The internal helpers `applyToHandle`, `localStateOf`, `presenceStateOf` and
`mediaElementOf` are not exposed. `export type RoomPlayerSync` is the `ReturnType` of the
composable.

### `applyToHandle` in detail

```ts
for (const action of actions) {
    if (action.kind === 'seek' && mediaElementOf(handle)?.seeking === true) continue;
    if (action.kind === 'seek' && Date.now() < seekGuardUntil) continue;
    playerLog('remote', action.kind, { action, lockoutMs: 750, ...mediaSnapshot(media) });
    try {
        if (play or pause) { echoKind = kind; echoUntil = now + 750; }
        play → handle.play()
        pause → handle.pause()
        seek  → if |media.currentTime - target| > 0.05 then remoteSeekPending = true;
                handle.seek(target)
        else  → handle.setPlaybackRate(action.rate)
    } catch { /* provider mid-rebuild; the next room:control tick retries */ }
}
```

Two independent suppressors for seeks:

1. **A seek already running wins** — if the element is `seeking` (the viewer's own drag or
   a previous remote seek still settling), the action is dropped.
2. **Seek lockout** — for 750 ms after the viewer's own final seek, remote seeks are
   dropped because the room may still hold the pre-seek position.

The `> 0.05` test decides whether an `seeked` event will actually follow: a target within
50 ms of the current position produces no event, so no `remoteSeekPending` is armed.

`set-rate` has no guard and no echo: rate changes are not reported back by the player at
all (the room rate arrives only through `room:control`).

## `useRoomPlayerMediaEvents.ts`

```ts
export interface RoomPlayerMediaEventsOptions {
    sync: RoomPlayerSync;
    emit: RoomPlayerEmits;
    player: () => VideoJsPlayerApi | null;
    volume: { apply: () => void };
    autoplayBlocked: Ref<boolean>;
    advanceOnEnded: () => string | null;
}
```

### Handlers

| Handler | Behaviour | Guard interaction |
| --- | --- | --- |
| `onReady` | `volume.apply()` then `emit('ready')` | – |
| `onPlay` | Logs, clears the autoplay prompt, emits `local-play` unless echo; logs `play`; emits `presence-change` | `takeEcho('play')` |
| `onPause` | Logs; emits `local-pause` only when not an echo, `media.ended !== true`, and `sourceAttached()`; logs `pause`; emits `presence-change` | `takeEcho('pause')` |
| `onSeeked` | If not a remote seek: while `scrubbing.value`, mark the scrub; otherwise `guardSeeks()` and emit `local-seek`. Always `presence-change` + `scheduleSeekEnd()` | `consumeRemoteSeek()` |
| `watch(scrubbing)` | On release with `scrubSeekPending`: clear it, `guardSeeks()`, emit `local-seek` | Deliberately not gated by the lockout |
| `onSeeking` | Emits `local-seek-progress` (250 ms throttle) unless a remote seek is pending; emits `seek-preview(true, ms)` (200 ms throttle) | `isRemoteSeekPending`, `takeSeekProgressSlot`, `takeSeekPreviewSlot` |
| `onWaiting` / `onStalled` | Both call `sync.noteStall()` | – |
| `onPlaying` | Logs `loading-end` if buffering, clears buffering, clears a recovered error, `presence-change` | – |
| `onCanplay` | Same as `onPlaying`, plus `emit('ready')` so the room re-applies position after a rendition switch | – |
| `onLoadstart` | Logs `loading-start`, sets buffering, clears the media error, applies the saved volume | – |
| `onMediaError` | Clears buffering, stores the error text, logs `error` with `media.error.code ?? 0`, `presence-change` | – |
| `onEnded` | Logs; logs transition `pause` at the end position; `advanceOnEnded` → `local-ended(itemId)`; otherwise `local-seek(endSec)` + `local-pause` | Bypasses echo/seek guards |
| `onAutoplayBlocked` | Logs, sets `autoplayBlocked = true`, `presence-change` | – |
| `resumeFromPrompt` | From the prompt click: `volume.apply()`, `markEcho('play')`, `handle.play()` | Echo marks the resulting play |
| `sourceAttached()` (internal) | True when there is no media element (YouTube) or `media.currentSrc !== ''` | Used by `onPause` |
| `clearRecoveredError()` (internal) | When the element has no error: clears `mediaError` and calls `dismissPlayerError(media)` | Engine error dialog |

`onEnded` end position: `media.duration` when finite and > 0, else `readTimeSec()`.

`onLoadstart` reapplying the volume covers the audio-rendition swap case described in
`videojs-player.md`.

## The local ↔ remote loop

### Who calls what

```mermaid
sequenceDiagram
    participant V1 as "Viewer A player"
    participant S as "Room server"
    participant V2 as "Viewer B player"
    participant ST as "stores/room.ts"

    V1->>V1: media play event
    V1->>V1: takeEcho('play') false
    V1->>S: playback:play
    S-->>V2: room control frame with paused, positionMs and serverNowMs
    V2->>ST: onControl parses toRoomPlayback
    ST->>ST: decideSyncAction(local, room, serverNow, rtt)
    ST->>V2: applyActions([{kind:'play'}])
    V2->>V2: echoKind='play', echoUntil=now+750
    V2->>V2: handle.play()
    V2->>V2: media play event
    V2->>V2: takeEcho('play') true → no emit
```

The echo guard is what stops the loop from bouncing: applying a remote play sets
`echoKind`, and the media element's own `play` event consumes it instead of emitting
`local-play`. `takeEcho` clears the mark on every call, so only the first play or pause
event after a remote action can be treated as an echo: a viewer's pause right after a
remote play is reported, and the mark is gone.

### Seek path with the lockout

```mermaid
sequenceDiagram
    participant U as "Viewer dragging the slider"
    participant P as "RoomPlayer + sync"
    participant S as "Room server"
    participant R as "Room players"

    U->>P: pointerdown then repeated seeks, a seeking event per move
    P->>P: takeSeekProgressSlot 250ms → local-seek-progress
    P->>P: takeSeekPreviewSlot 200ms → seek-preview(true, ms)
    S-->>R: playback.seekPreview for other viewers
    U->>P: pointerup → scrubbing=false
    P->>P: watch(scrubbing) with scrubSeekPending
    P->>P: guardSeeks() → seekGuardUntil = now + 750
    P->>S: local-seek(final)
    S-->>R: room control frame with the new position
    R->>R: remote seek applied (unless its own seek is running or guarded)
```

Order matters: `guardSeeks()` runs before `emit('local-seek')`, so a `room:control` frame
that still carries the old position cannot drag the playhead back while the viewer's own
seek is in flight.

### Periodic drift correction

Besides `room:control`, a `session:clock` frame arrives roughly once per second.
`useRoomFeed.onClock` blends the server clock (`observeServerNowMs`) and calls
`store.applyToPlayer(...)`, so a missed play/pause or drift is corrected within about a
second. `decideSyncAction` then produces at most one play/pause, one optional seek, and
optionally a rate action:

```mermaid
flowchart TD
    A["local + room + now + rtt"] --> B["expectedSec = expectedTimeSec of room"]
    B --> C{"room paused but local playing?"}
    C -->|yes| D["action pause"]
    C -->|no| E{"room playing and local paused, not at end?"}
    E -->|yes| F["action play"]
    E -->|no| G["no play or pause action"]
    D --> H{"local buffering?"}
    F --> H
    G --> H
    H -->|yes| Z["no seek, no rate change"]
    H -->|no| I{"drift beyond threshold?"}
    I -->|yes| J["action seek clamped to duration"]
    I -->|no| K{"drift negative inside catch-up band?"}
    K -->|yes| L["action set-rate catchUpRate"]
    K -->|no| M{"converged and rate differs from room?"}
    M -->|yes| N["action set-rate room.playbackRate"]
    M -->|no| O["nothing"]
```

`atEnd` is `localEnded && endSec !== null && expectedSec >= endSec`: an ended clip stays
put, and the `ended` sender (`local-ended` or seek+pause) is what stops the room instead
of replaying the tail. See `player-sync.md` for the math.

## Scrub state and the slider

`web/app/player/scrubbing.ts` exports a single module-level `ref(false)`.
`SkinTimeSlider.vue` sets it true on pointer down and false on pointer up. Both providers
watch it:

- HTML path: `useRoomPlayerMediaEvents`'s `watch(scrubbing)` sends the final `local-seek`.
- YouTube path: `YoutubeIframePlayer.vue`'s own `watch(scrubbing)` does the same, and its
  poll loop calls `onScrubPreview` while the flag is true.

The flag is global per page, not per player instance; only one player is mounted per page
in practice.

## Unclear / not covered here

- The exact ordering between `room:control` and `session:clock` frames is a server
  property; the client tolerates either order by re-running `applyToPlayer` on both.
- `RoomPlayer.vue` does not react to `itemId` changes itself beyond telemetry.
