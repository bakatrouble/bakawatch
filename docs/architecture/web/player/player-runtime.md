# Player runtime helpers

Files: `web/app/player/playerLog.ts` (103 lines), `web/app/player/autoplay-signal.ts` (54),
`web/app/player/automatic-mute.ts` (15), `web/app/player/playback-rights.ts` (18).

Small cross-cutting modules: the debug console log, the browser autoplay probe, the
"this mute was not the viewer's" marker, and the playback-rights injection key.

## `playerLog.ts`

Debug logging to the browser console only — nothing here reaches the telemetry exporters
(the module comment says so explicitly).

Caught errors are a separate channel and are not gated by `bakawatch.debugPlayer`: every
`catch` under `web/packages/player/src` that swallows its error logs it with
`console.error('<operation>:', error)`. The only exception is the telemetry emitter's own
guards, which must not re-enter telemetry; none live under the player source.

| Export | Behaviour |
| --- | --- |
| `MEDIA_EVENTS` (internal) | 20 event names: `loadstart`, `emptied`, `loadedmetadata`, `loadeddata`, `canplay`, `canplaythrough`, `play`, `playing`, `pause`, `waiting`, `stalled`, `seeking`, `seeked`, `ended`, `ratechange`, `durationchange`, `volumechange`, `suspend`, `abort`, `error` |
| `playerDebugEnabled()` | `true` in dev builds; in production only when `localStorage['bakawatch.debugPlayer'] === '1'`; storage errors read as false |
| `stamp()` (internal) | ISO time sliced to `HH:MM:SS.mmm` |
| `mediaSnapshot(media)` | Compact state: `t`, `paused`, `ended`, `seeking`, `readyState`, `networkState`, `rate`, `error` code, `bufferedEnd`, `duration`, `src` (first 120 chars); `{ media: null }` when there is no element |
| `playerLog(source, event, detail = {})` | `console.debug('[player <stamp>] <source>: <event> <json>')`, only when enabled |
| `installMediaDebugLog()` | Installs one capture-phase `useEventListener` on `document` for all `MEDIA_EVENTS`; logs only when enabled and `event.target instanceof HTMLMediaElement`; guarded by a module flag so it installs once |

Call sites use `source` = `'local'`, `'remote'`, `'sync'`, `'clock'`, `'control'`,
`'media'`. Examples: `playerLog('remote', action.kind, { action, lockoutMs,
mediaSnapshot })` in `useRoomPlayerSync`; `playerLog('local', 'ended', ...)` in
`useRoomPlayerMediaEvents`; `playerLog('clock', verdict, ...)` in `server-clock.ts`.

The comment on `installMediaDebugLog` states the capture-phase document listener receives
the non-bubbling media events from any element, including the one inside `<hlsjs-video>`.

`RoomPlayer.vue` calls `installMediaDebugLog()` during setup.

## `autoplay-signal.ts`

Reads the browser's own autoplay signal before the room shows its click-to-play prompt.

```ts
export type AutoplaySignal = 'allowed' | 'blocked' | 'unknown';
export interface AutoplayEnv {
    permissions?: { query(descriptor: { name: string }): Promise<{ state: string }> };
    featurePolicy?: { allowsFeature(feature: string): boolean };
}
```

| Function | Behaviour |
| --- | --- |
| `browserEnv()` (internal) | `navigator.permissions` and `document.featurePolicy` when the globals exist |
| `policyAllows(env)` (internal) | `featurePolicy.allowsFeature('autoplay')`, `undefined` on throw |
| `readAutoplaySignal(env = browserEnv())` | `blocked` when the policy disallows; `unknown` when there is no `permissions.query`; otherwise queries `{name:'autoplay'}`: `granted` → `allowed`, `denied` → `blocked`, throw → `unknown` |

Both sources are partial: Chromium rejects the `autoplay` permission name (so the query
throws → `unknown`), and `featurePolicy.allowsFeature` returning `true` says nothing about
the user's own autoplay setting. `unknown` keeps the play-then-muted-retry path.

Consumer: `useVideoJsControls.reportRefused()` — `allowed` produces one more `play()`
without showing the prompt; anything else calls `notifyAutoplayBlocked()`.

## `automatic-mute.ts`

Distinguishes browser-caused mutes from viewer actions.

| Export | Behaviour |
| --- | --- |
| `markAutomaticMute(media)` | Adds the object to a module-level `WeakSet` |
| `consumeAutomaticMute(media)` | `WeakSet.delete` — true exactly once per mark |

Flow: `useVideoJsControls.play()` marks the element before setting `media.muted = true` for
the autoplay retry; `usePlayerVolume.onVolumeChange()` calls `consumeAutomaticMute` and
skips saving when it returns true, so the viewer's saved volume is never overwritten by the
retry mute.

Entry point for the browser behaviour: `autoplay-signal.ts` and the muted retry in
`useVideoJsControls`; the storage side is `stores/device-prefs.ts`
(`bakawatch.playerVolume`, `bakawatch.playerMuted`).

## `playback-rights.ts`

```ts
export const PLAYBACK_RIGHTS: InjectionKey<ComputedRef<boolean>> = Symbol('playbackRights');
export function providePlaybackRights(canControl: ComputedRef<boolean>): void
export function usePlaybackRights(): ComputedRef<boolean>
```

The server allows `playback:*` mutations only to owners and co-hosts (`gate::can_mutate`
in the Rust server); the room page provides that flag:

```ts
// pages/Room.vue
const canMutate = computed(() => role.value === 'owner' || role.value === 'cohost');
providePlaybackRights(canMutate);
```

`usePlaybackRights()` injects the flag with a default of `computed(() => true)`, so a
player mounted without a provider keeps its controls enabled.

Readers: `SkinPlayButton` (hide when not allowed), `SkinTimeSlider` (no scrub or
keyboard seek), `SkinSettingsMenu` (no Speed row), `SkinSponsorSkip` (no manual skip),
`SkinFeedback` (feeds `canControl` into the shortcuts), and `useViewerMediaPreferences`
(uses the same `canMutate` for preference sends).

## Telemetry emitted by the player code

Not defined in this folder, but called from it (`web/app/telemetry/events.ts`). Listed so
the side-effect tables elsewhere are complete:

| Event | Emitter | Fields |
| --- | --- | --- |
| `player.transition` | `useRoomPlayerSync.logTransition`, `YoutubeIframePlayer.logTransition` | `player.transition` (`play`/`pause`/`loading-start`/`loading-end`/`error`), rounded time, optional media error code, room attribute |
| `player.buffer` | `useRoomPlayerSync.noteStall` | item id, room attribute |
| `sync.drift-correction`, `sync.skipped`, `sync.remote-seek-applied` | `stores/room.ts` / page `applyToPlayer` through `logSyncDecision` | action, drift bucket, skip reason |
| `presence.send-batch` | `usePresenceReporter` via `notePresenceSend` | sends per minute, emitted at most once a minute |

All are emitted through `emitTelemetryEvent`; see `docs/telemetry.md` for the transport.
