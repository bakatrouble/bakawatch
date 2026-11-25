# 06 — Web client workers

The SPA runs its own timers: a reconnect loop, a clock estimate, heartbeat
senders, view-local polls, debouncers, and localStorage writers. Everything
here lives in `web/src/`.

```mermaid
flowchart TD
  RS["RoomSocket (reconnect loop)"] -->|"open → room:join"| SRV(("server"))
  SRV -->|"session:clock 20s"| CLK["clock blend"]
  CLK --> APPLY["applyToPlayer (drift check)"]
  PR["presence poll 500ms"] -->|"participant:update"| SRV
  CP["pointer throttle 50ms + heartbeat 1s"] -->|"cursor:point"| SRV
  LS["local-share responder"] -->|"local-media:chunk"| SRV
  SRV -->|"local-media:read"| LS
  SRV -->|"room:control"| RP["remote pointer 250ms"]
  DP["device prefs store"] --> LSTOR(("localStorage"))
  SS["subtitle style watch"] --> LSTOR
```

## Reconnect backoff

File: `web/src/realtime/ws.ts` (`RoomSocket`).

- Constants: `RECONNECT_BASE_MS = 500`, `RECONNECT_MAX_MS = 10_000`.
- `backoffDelayMs(attempt) = min(10_000, 500 * 2^attempt) * (0.8 + random*0.4)`.

```mermaid
flowchart TD
  A["open()"] --> B["status connecting (attempt 0) or reconnecting"]
  B --> C["new client, bridge known S2C types"]
  C --> D["connect()"]
  D -->|"resolved"| E["attempts = 0, status open, sendJoin"]
  D -->|"rejected"| F["scheduleReconnect"]
  G["client.onClose (current socket, not closed)"] --> F
  F --> H{"closed or joinRejected?"}
  H -->|"yes"| Z["no timer"]
  H -->|"no"| I["compute delay, log attempt"]
  I --> J["status reconnecting"]
  J --> K["setTimeout(open, delay)"]
```

- Every successful open clears the attempt counter and re-sends the stored
  `RoomJoinInput` (so a socket that reconnects rejoins the same room, keeping a
  retried join password in memory only).
- `close()` sets `closed`, clears the timer, closes the client and reports
  `closed`. `onBeforeUnmount` in `useRoomConnection` calls it.
- A `room:join:rejected` frame sets `joinRejected`, which stops the loop until
  `retryJoin(password)` or a snapshot/capabilities frame clears it. This
  prevents a rejected password from retrying forever.
- Telemetry: `logReconnectAttempt(attempt, delay)` per scheduled retry,
  `logSocketStatus(status)` for every status except `reconnecting`.
- Failure behaviour: connection promise rejection and a close after open are the
  same path. There is no cap on attempts, only on the delay; the loop runs until
  the page closes the socket or a join is rejected.

## Clock sync

Files: `web/src/player/server-clock.ts`, handlers in
`web/src/composables/useRoomFeed.ts` (`onClock`), `web/src/pages/Player.vue`,
`web/src/pages/Control.vue`, `web/src/pages/Embed.vue`.

- Input: `session:clock` frames from the server (`serverNowMs`, `rttMs`),
  produced once per pong (about every 20 s at the default ping interval).
- `observeServerNowMs(serverNowMs, clientNow, rttMs)`:
  - sample = `serverNowMs + rtt/2 - clientNow`;
  - the first sample sets the offset;
  - later samples within ±10 s (`OUTLIER_MS`) are blended with
    `OFFSET_BLEND = 0.2`;
  - samples beyond that are rejected as outliers;
  - `RTT_BLEND = 0.3` smooths the RTT.
- After blending, `useRoomFeed.onClock` calls `store.applyToPlayer`, which runs
  `decideSyncAction(local, room, serverNowEstimateMs(), getLastRttMs())` and
  applies play/pause/seek actions when the local player drifted past
  `driftThresholdSec(rtt)`. A stall (`buffering`) suppresses the drift seek.
- `resetServerClock()` exists but has no caller in the app; the estimate lives
  for the page's lifetime.

## Presence reporter

File: `web/src/composables/usePresenceReporter.ts`.

- Poll: `useIntervalFn(tick, 500)`, started at setup and stopped on unmount.
- Send conditions (`shouldSend`): no previous send, room changed, `paused` or
  `loading` flipped, `error` text changed, playhead moved ≥ 750 ms
  (`PRESENCE_DRIFT_MS`), or 2000 ms elapsed (`PRESENCE_HEARTBEAT_MS`).
- Gated on `isJoined()` (socket open and first snapshot seen) and `canSend()`
  (owner/moderator only; guests do not send).
- Message: `participant:update { roomId, paused, loading, error, currentTimeMs }`.
  With no player it reports `IDLE_PRESENCE` (`paused: true`, `loading: false`,
  `currentTimeMs: 0`) so the viewer still appears in the strip.
- Side effects: local `lastSent`/`lastSentAt`, and
  `notePresenceSend(undefined, roomId)` telemetry.
- `reportNow()` is exposed so player state flips can nudge a send between polls.
- Failure: a failed `send` returns false without updating `lastSent`, so the
  next poll retries.

## Heartbeats driven by the server

The server's ping is what keeps the socket alive; the browser WebSocket API
answers pings at the protocol level, and the only app-level consequence is the
`session:clock` reply. The client sends no heartbeat of its own except the
presence poll above and the pointer heartbeat below.

## Shared-pointer sender

File: `web/src/composables/useCursorPointer.ts`. Constants in
`web/src/player/cursor-point.ts`: `CURSOR_POINT_SEND_INTERVAL_MS = 50`,
`CURSOR_POINT_HEARTBEAT_MS = 1000`, server TTL 3 s.

- Active only while the configured activation is held (right/middle button or a
  key) over the picture and pointer sharing is on.
- Move: `sendPosition` sends `cursor:point {active: true, x, y}` now, or sets a
  single `setTimeout` for the remainder of the 50 ms window. Positions are
  normalized to the picture rect; outside the picture the marker is cleared
  (`active: false`).
- While held, a 1 s interval re-sends the last position so the server TTL does
  not expire the marker.
- Release paths: pointer up, window blur, key up, pointer leave, tab hidden
  (`visibilitychange`), and the sharing setting turning off. Any of them clears
  both timers and sends one `active: false`.
- Teardown: `onScopeDispose` releases, detaches element listeners, and removes
  the window/document listeners.

## Remote pointer ticker

File: `web/src/stores/room-pointers.ts`.

- `set(frame)` is fed from every `room:control` frame
  (`useRoomFeed.onControl`). A non-empty list starts a 250 ms interval; an empty
  one stops it.
- Each tick bumps a `ref` so the computed `views` re-evaluates; opacity comes
  from `pointerOpacity(updatedAt, serverNowEstimateMs())`.
- When every pointer's opacity is ≤ 0 the interval stops itself until the next
  frame. `onScopeDispose(stopTimer)` also stops it.
- Side effects: none beyond the ref; this is how a pointer fades out without a
  new frame (the server has no TTL sweeper, see [02](02-room-runtime.md#what-has-no-sweeper)).

## Ambient-light sampler

File: `web/src/components/room/RoomStage.vue` (helpers in
`web/src/components/room/ambient-light.ts`).

- `STATE_POLL_MS = 200`: the sampler looks at the media element, its source and
  playback state five times a second.
- A frame is drawn only when `shouldSampleFrame` allows it (setting on, tab
  visible, source readable, video playing) and `sampleDue` says the ~5 fps
  interval passed. Reduced motion draws one still per source.
- Sampling reads a 16×9 copy of the frame into a canvas and cross-fades it over
  `FADE_MS = 600` in two stacked layers.
- Started when the device pref is on (`watch(ambientLight)` and `onMounted`);
  stopped and reset when the pref turns off or the component unmounts. A
  SecurityError on `getImageData` blocks that source permanently
  (`blockedKey`).

## YouTube iframe poll

File: `web/src/components/player/YoutubeIframePlayer.vue`.

- `POLL_MS = 500`, `useIntervalFn(pollPlayer, 500, { immediate: false })`,
  resumed in `onMounted` and paused in `onUnmounted`.
- Each poll reads the player clock into `currentSec`, calls `syncMedia()` to
  push a snapshot to the skin adapter, and feeds the scrub preview while
  scrubbing.
- The poll is the source of the presence state this surface reports
  (`getPresenceState` reads the same clock, `buffering` flag and media error).
- Failure: with no player (`player === null`) the poll returns immediately.

## Display ticks

| Surface | File | Period | Purpose |
|---------|------|--------|---------|
| Control page clock | `web/src/pages/Control.vue` | 500 ms | refreshes `nowMs` so the projected position advances between `room:control` frames |
| Presence list | `web/src/components/room/RoomPresence.vue` | 1 s | ages each viewer; dims past `STALE_MS` 10 s, hides past `HIDE_MS` 60 s |

The presence list's aging uses `serverNowEstimateMs(nowMs) - user.updatedAt`, so
a viewer whose background tab stopped sending `participant:update` is hidden
locally even though the server still holds the row.

## Seek-preview timers

- Sender player surfaces (`web/src/composables/useSeekPreview.ts`):
  throttle 200 ms while scrubbing, then a 250 ms debounce that emits the final
  `active: false`. `dispose` clears the pending timer.
- Video.js surface (`web/src/components/player/room/useRoomPlayerSync.ts`):
  the same 250 ms preview throttle and 250 ms seek-end debounce, plus a 250 ms
  throttle on in-progress `playback:seek` reports (kept in step with the
  server's seek bucket).
- Remote display (`web/src/stores/room-seek-preview.ts`): each preview
  re-arms a 5 s `setTimeout`; the text clears when it fires or on
  `clearSeekPreview`.

All of these are per-interaction; nothing runs while no one scrubs.

## Local-share responder

File: `web/src/composables/useLocalShare.ts`.

- Subscribes to `local-media:read` for the page's lifetime (`socket.on`,
  removed in `dispose`).
- Per frame: validate `requestId` and `localMediaId`, look the `File` up in the
  in-memory registry, validate and clamp `start`/`end`, slice the file.
- Reply: binary `local-media:chunk` frame when `sendBinary` succeeds
  (`u32 BE id length || requestId || bytes`), else JSON with base64 `data`.
  Errors reply JSON `{requestId, error}` with `provider_unavailable`,
  `invalid_range` or `read_failed`.
- The same composable registers a persisted-handle restore list on mount
  (`refreshRestore`) and re-reads files after a user gesture (`regrantAccess`);
  the persisted handles live in IndexedDB, the `File` objects do not survive a
  reload.
- ABR sharing (`useLocalAbr`) has no timers or subscriptions; `dispose` is a
  no-op.

## Preference persistence

| Store | File | Keys | Write timing |
|-------|------|------|--------------|
| Device prefs | `web/src/stores/device-prefs.ts` | `bakawatch.mobileRoomLayout`, `bakawatch.playerVolume`, `bakawatch.playerMuted`, `bakawatch.ambientLight`, `bakawatch.subtitlesEnabled`, `bakawatch.subtitleLanguage`, `bakawatch.pointerActivation`, `bakawatch.pointerKey`, `bakawatch.pointerSharing` | `useLocalStorage` with `flush: 'sync'`, `listenToStorageChanges: false`, `writeDefaults: false` |
| Subtitle style | `web/src/player/subtitle-style.ts` | `SUBTITLE_STYLE_KEY` | deep `watch` on the shared `ref`, saves on every change |
| Anonymous identity | `web/src/realtime/ws.ts` | `bakawatch.anon.uid`, `bakawatch.anon.secret` | created once on first anonymous join |

Facts:

- Parsing is defensive: any corrupt or absent value falls back to a documented
  default (for example `parsePlayerVolume` → 1, `parseAmbientLight` → on).
- No cross-tab synchronisation: `listenToStorageChanges` is false everywhere, so
  a change in one tab does not reach another.
- Write errors (quota, private mode) are swallowed: `onError` returns
  `undefined`, and `saveSubtitleStyle` catches. The in-memory value still
  applies.

## Local metadata probe

File: `web/src/composables/localMediaFiles.ts` `probeLocalMedia`.

- Creates a hidden `<video preload="metadata">` over an object URL and resolves
  on `loadedmetadata`, on `error`, or after a 15 s timeout, whichever comes
  first. `done` clears the timer and revokes the URL exactly once.
- Result: duration (finite and positive only) and `videoHeight` (null for audio
  or failure). ABR publishing uses the same probe per variant.

## UI-only timers

Cosmetic, listed so they are not mistaken for state machines:

| Timer | File | Delay | Effect |
|-------|------|-------|--------|
| copied flag | `web/src/composables/useCopiedFlag.ts` | 2000 ms default | clears a "Copied" label |
| connection toast | `web/src/composables/useConnectionToast.ts` | 1000 ms first-connect grace | shows "Still connecting" only if the first connect is slow |
| skin feedback | `web/src/components/player/skin/useSkinFeedback.ts` | 30 ms announce, 1000 ms indicator | re-announces text, clears a flashed indicator |
| volume popover | `web/src/components/player/skin/SkinVolumeControl.vue` | 200 ms open, 100 ms close | hover intent |
| double-click window | `web/src/components/player/skin/useSkinGestures.ts` | 350 ms | holds a single click until a possible double click is ruled out |
| control hide on pause | `web/src/components/player/skin/VideoSkin.vue` | one `requestAnimationFrame` | hides controls in the same frame as the pause |

## Library-owned client behaviour

- `@pinia/colada` is installed with no options in `web/src/main.ts`; its comment
  documents 5 s stale time and refetch on mount/focus/reconnect. Those refetches
  are library timers, not app code.
- Toast auto-dismiss comes from Nuxt UI's default duration; the app only sets
  `duration: 0` on in-progress toasts (`web/src/composables/useRoomToast.ts`).
- Browser OTel batch processors are covered in [01](01-process-lifecycle-and-egress.md#telemetry-batch-exporters).
