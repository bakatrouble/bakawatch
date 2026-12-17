# Player sync modules

Files: `web/app/player/sync.ts` (242 lines), `web/app/player/playback-sync.ts` (95),
`web/app/player/server-clock.ts` (76), `web/app/player/scrubbing.ts` (6),
`web/app/player/advance.ts` (24), `web/app/player/buffering-wait.ts` (40).

These modules are pure or near-pure: they parse wire frames, do the sync arithmetic, hold
the client/server clock estimate, and produce the user-facing wait text. The player
components apply their results; the room store calls them.

```mermaid
flowchart LR
    WS["room:control frame"] --> TRP["toRoomPlayback"]
    SC["session:clock frame"] --> CLK["server-clock observeServerNowMs"]
    TRP --> RB["RoomPlayback"]
    RB --> DEC["decideSyncAction"]
    LOC["player getLocalState"] --> DEC
    CLK --> DEC
    DEC --> ACT["SyncAction[]"]
    ACT --> AP["player.applyActions"]
```

## `sync.ts`

### Types

| Type | Fields / meaning |
| --- | --- |
| `RoomPlayback` | `paused`, `positionSec`, `playbackRate`, `serverNowMs`, `itemId`, `wait`, `stallNotice` |
| `RoomWait` | `viewers: string[]`, `capped: string[]` |
| `StallNotice` | `userIds: string[]`, `atMs` |
| `LocalPlayback` | `paused`, `currentTimeSec`, `playbackRate`, `ended`, `durationSec: number \| null`, `buffering?: boolean` |
| `PresenceSnapshot` | `paused`, `loading`, `error: string \| null`, `currentTimeMs` |
| `SyncAction` | `{kind:'play'} \| {kind:'pause'} \| {kind:'seek', targetSec} \| {kind:'set-rate', rate}` |
| `SyncDecision` | `actions: SyncAction[]`, `driftSec: number \| null`, `expectedSec` |

`REMOTE_SEEK_LOCKOUT_MS = 750` is exported here and used by `useRoomPlayerSync` and
`YoutubeIframePlayer` for the echo window, the seek guard and the YouTube suppression
window.

`RemoteSeekPreview` is re-exported from `playback-sync.ts` for consumers that already
import from `sync.ts`.

### Parsers

| Function | Input | Output |
| --- | --- | --- |
| `toRoomPlayback(message)` | `WireMessage` (flat S2C frame) | `RoomPlayback \| null` |
| `toRoomWait(raw)` | unknown | `RoomWait \| null` (null when no viewers) |
| `toStallNotice(raw)` | unknown | `StallNotice \| null` (needs ids and a numeric `atMs`) |
| `toRoomRole(message)` | `WireMessage` | `'owner' \| 'cohost' \| 'guest' \| null` (fails closed) |
| `toSeekPreview(message)` | `WireMessage` | `RemoteSeekPreview \| null` (only when `active === true`) |

`toRoomPlayback` field resolution:

- Clock presence (fail closed): the frame must carry a boolean `paused` AND a position
  (`positionMs`, else `currentTimeMs`, else `positionSec`). Otherwise it returns `null` and
  the caller ignores the frame. A frame without a play state never reads as "paused".
  The server always sends `paused` in `playback`, so real frames are unaffected.
- Position: `positionMs / 1000` when present, else `positionSec`; clamped to `>= 0`.
- Rate: `playbackRate` else `rate` else 1; non-positive becomes 1.
- `serverNowMs`: the frame's value, else `Date.now()`.
- `paused`: the frame's boolean (required, see above).
- `itemId`: string or `null`.

`toSeekPreview` reads `message.seekPreview` (an object) and requires
`preview.active === true`; `targetMs` and `updatedAt` default to 0, `userId` may be null.

### `decideSyncAction(local, room, nowMs, rttMs)`

Returns the minimal action list that converges the local playhead onto the room clock.

```mermaid
flowchart TD
    S["decideSyncAction"] --> D1["durationSec = finite positive local duration or null"]
    D1 --> D2["localEnded = local.ended or currentTime at or past duration"]
    D2 --> D3["endSec = duration, else the ended playhead"]
    D3 --> D4["expectedSec = expectedTimeSec(room anchor, now)"]
    D4 --> P1{"room paused and local playing?"}
    P1 -->|yes| PA["push pause"]
    P1 -->|no| P2{"room playing, local paused, not atEnd?"}
    P2 -->|yes| PL["push play"]
    P2 -->|no| P3["no play/pause"]
    PA --> B1{"local.buffering?"}
    PL --> B1
    P3 --> B1
    B1 -->|yes| OUT["return: no seek, no rate"]
    B1 -->|no| T1{"isBeyondThreshold?"}
    T1 -->|yes| SK["target = clamp expected to 0..duration; skip when localEnded and target at or past endSec; push seek"]
    T1 -->|no| C1{"room playing?"}
    C1 -->|no| OUT
    C1 -->|yes| C2["catchUp = catchUpRate(room rate, drift)"]
    C2 --> C3{"catchUp differs from local rate by more than 0.01?"}
    C3 -->|yes| SR["push set-rate catchUp"]
    C3 -->|no| C4{"catchUp null and drift within CATCH_UP_CLEAR_SEC and local rate differs from room rate?"}
    C4 -->|yes| RR["push set-rate room.playbackRate"]
    C4 -->|no| OUT
```

Facts behind the branches:

- `atEnd = localEnded && endSec !== null && expectedSec >= endSec`. An ended clip at its
  end is never restarted; the `ended` sender pauses the room instead of replaying the tail.
- The play action is suppressed when `atEnd`; the pause action is not suppressed.
- `buffering` suppresses only the drift seek and the rate actions, not play/pause.
- The seek target is clamped to the local duration when known, so a room position past the
  end of a shorter local clip does not seek beyond it.
- `driftSec` is `local.currentTimeSec - expectedSec` when both are finite, else `null`.
- The returned `driftSec` and `expectedSec` are logged by the store
  (`logSyncDecision`).

Consumers: `stores/room.ts` `applyToPlayer`, plus the page-level equivalents in
`pages/Embed.vue`, `pages/Player.vue` and `pages/Control.vue`.

## `playback-sync.ts`

Pure math; no DOM and no player.

| Export | Value / behaviour |
| --- | --- |
| `DRIFT_THRESHOLD_SEC` | `0.8` — floor for the absolute drift before an authoritative seek |
| `CATCH_UP_MAX_SEC` | `3.0` — upper bound of the catch-up band |
| `CATCH_UP_BOOST` | `1.4` — temporary rate factor |
| `CATCH_UP_MAX_FACTOR` | `1.5` — hard ceiling relative to the room rate |
| `RATE_SCHEMA_MAX` | `3` — absolute rate ceiling |
| `CATCH_UP_CLEAR_SEC` | `0.35` — drift at or below this restores the room rate |
| `REMOTE_SEEK_STALE_MS` | `2500` — a preview older than this is not shown |
| `PlaybackSyncState` | `{ paused, playbackRate, timelineAnchorMs, serverNowMs }` |
| `expectedTimeSec(state, nowMs)` | Paused → anchor; playing → `anchor + elapsed * rate`, elapsed clamped at `>= 0` |
| `driftThresholdSec(rttMs = 0, baseSec = 0.8)` | `max(base, rttMs/2000 + 0.25)` so high-latency peers do not seek every tick |
| `isBeyondThreshold(currentSec, expectedSec, thresholdSec)` | Absolute difference, false when either value is non-finite |
| `catchUpRate(roomRate, driftSec)` | `null` unless the drift is negative and inside `(0.8, 3.0]`; else `min(min(roomRate*1.5, 3), max(roomRate, roomRate*1.4))` |
| `RemoteSeekPreview` | `{ active, userId, targetMs, updatedAt }` |
| `isRemoteSeekActive(preview, selfId, nowMs?, staleMs?)` | False when inactive or when it is this user's own preview; true when `updatedAt` is missing or zero; else fresh within `staleMs` |

`catchUpRate` only boosts when the local playhead is **behind** (`driftSec < 0`); being
ahead is corrected by the seek branch instead.

## `server-clock.ts`

Module-level state (one estimate per page): `offsetMs`, `hasSample`, `lastRttMs`.

| Function | Behaviour | Side effects |
| --- | --- | --- |
| `getLastRttMs()` | Last blended RTT | none |
| `observeRttMs(rttMs)` | Exponential blend (`RTT_BLEND = 0.3`) over the previous value; invalid input returns the old value | updates `lastRttMs` |
| `estimateOffsetMs(serverNowMs, clientNowMs?, rttMs?)` | `serverNowMs + rttMs/2 - clientNowMs` | none |
| `observeServerNowMs(serverNowMs, clientNowMs?, rttMs?)` | First sample initialises; a sample within `OUTLIER_MS = 10 000` blends (`OFFSET_BLEND = 0.2`); a wilder sample is rejected | updates the offset, calls `playerLog('clock', verdict, ...)` |
| `serverNowEstimateMs(clientNowMs?)` | `clientNowMs + offsetMs` | none |

Constants are module-private: `OUTLIER_MS = 10_000`, `OFFSET_BLEND = 0.2`, `RTT_BLEND = 0.3`.

Feed: `useRoomFeed.onClock` calls `observeServerNowMs(message.serverNowMs)` on each
`session:clock` frame, then re-runs `store.applyToPlayer(...)`. `decideSyncAction` receives
`serverNowEstimateMs()` and `getLastRttMs()`.

## `scrubbing.ts`

```ts
export const scrubbing = ref(false);
```

A single module-level `ref` shared by the time slider (writer) and both providers'
`watch(scrubbing)` (readers). While true, seeks are not reported one by one; the final
position is reported once on release. No persistence, no timers.

## `advance.ts`

```ts
export interface AdvanceCandidate { id: string; }
export function advanceTargetForEnded(items: readonly AdvanceCandidate[], endedItemId: string): string | null
```

Returns the ended item's id only when the list has at least two items, the id is non-empty
and equals `items[0].id` (the head of the queue, which is the current item). Otherwise
`null`, and the player falls back to the seek+pause stop. Used by
`stores/room.ts`'s `advanceOnEndedId`, passed down as the `advanceOnEnded` prop.

## `buffering-wait.ts`

| Export | Value / behaviour |
| --- | --- |
| `WAIT_CAP_SEC` | `30` — matches `WAIT_CAP_MS` in `crates/schema/src/room/rules/playback/wait.rs` |
| `STALL_NOTICE_MS` | `8000` — how long the "stopped waiting" note stays |
| `joinNames(userIds, nameOf)` | Comma-joined names in order; an unknown id renders as the id |
| `waitingText(wait, nameOf)` | `"Waiting for <names>..."`, or `null` when there is no wait |
| `stallNoticeText(notice, nowMs, nameOf)` | `"Stopped waiting for <names> after 30 s"` while within `STALL_NOTICE_MS`, else `null` |

Pure functions; used by `composables/useBufferingWaitToast.ts`, which renders the wait as a
toast rather than a player overlay. The server-side wait policy is described in
`docs/buffering-wait.md`.
