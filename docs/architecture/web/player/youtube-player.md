# YouTube provider (IFrame player)

Files: `web/app/components/player/YoutubeIframePlayer.vue` (388 lines),
`web/app/components/player/youtube/youtube-media.ts` (356),
`web/app/components/player/youtube/youtube-media-bridge.ts` (137),
`web/app/components/player/youtube/youtube-media-state.ts` (279),
`web/app/components/player/youtube/youtube-media-lists.ts` (220).

The YouTube path plays items through the official IFrame Player API instead of the
proxy/HLS path. To keep one control skin for both providers, the component registers a
custom element, `<youtube-media>`, that presents the YouTube player through the same media
surface the Video.js store reads (currentTime, duration, paused, volume, muted,
playbackRate, readyState, error, videoRenditions, textTracks). The skin is placed inside a
`video-player` element exactly as on the HTML path.

```mermaid
flowchart LR
    YT["YT.Player (iframe)"] -->|"poll every 500 ms + events"| COMP["YoutubeIframePlayer.vue"]
    COMP -->|"syncMedia() → pushSnapshot"| MED["youtube-media element"]
    MED -->|"MediaAttachMixin registers with store"| STORE["video-player store"]
    STORE -->|"controller.play / seek / setVolume / ..."| BR["youtube-media-bridge"]
    BR --> YT
    STORE --> SKIN["VideoSkin control bar"]
    SKIN --> STORE
```

## `YoutubeIframePlayer.vue`

### Props and emits

| Prop | Type | Purpose |
| --- | --- | --- |
| `videoId` | `string` | YouTube id |
| `playbackRate` | `number` | Room rate, applied through `applyRoomRate()` |
| `remoteSeeker` | `string \| null` | Another viewer's scrub text |
| `advanceOnEnded` | `string \| null` | Ended item id when the queue should advance |
| `roomId` | `string \| null` | Telemetry room slug |

Emits: `ready`, `local-play`, `local-pause`, `local-seek(positionSec)`,
`local-seek-progress(positionSec)`, `local-ended(itemId)`, `presence-change`,
`seek-preview(active, targetMs)`. Note there is no `stream-change` and no
`autoplay-blocked`: YouTube items carry no server stream choices, and the provider has its
own autoplay behaviour.

### State

| Name | Meaning |
| --- | --- |
| `mountRef` | Div the IFrame API renders into |
| `mediaRef` | The `<youtube-media>` element |
| `volume` | `usePlayerVolume(() => mediaRef.value)` |
| `player` | The `YTPlayer` instance (`null` before load) |
| `suppressUntil` | Timestamp until which a locally detected seek is not reported (remote action echo) |
| `echoKind`, `echoUntil` | Play/pause echo guard, same shape as the HTML path |
| `buffering` | Mirrors YT `BUFFERING` |
| `mediaError` | Error text, string form |
| `scrubSeekPending` | A scrub's final position still needs its `local-seek` |
| `lastProgressAt` | 250 ms throttle clock for `local-seek-progress` |
| `currentSec` | Playhead for `ended` emits and telemetry (the adapter keeps its own copy) |

Timers and helpers: `POLL_MS = 500`, `useIntervalFn(pollPlayer, POLL_MS, { immediate: false })`
started in `onMounted` and paused in `onUnmounted`; `useSeekPreview` provides
`onScrubPreview`, `scheduleSeekEnd`, `disposeSeekPreview`.

### Functions

| Function | Behaviour | Side effects |
| --- | --- | --- |
| `takeEcho(kind)` | Same semantics as the HTML path | Clears `echoKind` |
| `logTransition(...)` | Adds `roomId` | `logPlayerTransition` |
| `toMediaError()` | `mediaError` → `{ code: 0, message }` | none |
| `pollPlayer()` | `readClock` → `currentSec`; `syncMedia()`; while scrubbing, `onScrubPreview` | Adapter push, seek-preview emits |
| `onStateChange(data)` | Maps the YT state to `local-play`/`local-pause`, handles `ended`, logs, nudges presence | Emits, telemetry, `syncMedia()` |
| `onSeekCommit(targetSec)` | `player.seekTo(target, true)`; scrub throttling or `local-seek`; preview end | Seek on provider, emits |
| `setPlaying(want)` | `playVideo()` / `pauseVideo()` | Provider command |
| `applyActions(actions)` | Sets `suppressUntil`, then applies play/pause/seek/set-rate | Provider commands, echo marks |
| `getLocalState()` | `LocalPlayback` from `readClock`/`readPlayerState`/`readDuration` | none |
| `getPresenceState()` | `PresenceSnapshot` | none |
| `getMediaElement()` | Always `null` | none |

`onStateChange` in detail:

```ts
const ended = state === 0;                       // YOUTUBE_PLAYER_STATE.ended
buffering = state === 3;                          // buffering
const syncEvent = youtubeStateToSyncEvent(state); // playing → local-play; paused/ended → local-pause
if (syncEvent !== null) {
    if (ended && props.advanceOnEnded) emit('local-ended', props.advanceOnEnded);
    else {
        const kind = syncEvent === 'local-play' ? 'play' : 'pause';
        const echo = takeEcho(kind);
        if (ended) emit('local-seek', Math.max(0, currentSec.value));
        if (ended || !echo) emit(syncEvent === 'local-play' ? 'local-play' : 'local-pause');
    }
    logTransition(syncEvent === 'local-play' ? 'play' : 'pause', currentSec.value);
}
emit('presence-change');
syncMedia();
```

Unlike the HTML path, `ended` bypasses the echo guard: the end position must reach the
room even if the last play was remote.

`onSeekCommit`:

```ts
player.seekTo(Math.max(0, targetSec), true);
currentSec.value = target;
if (scrubbing.value) { scrubSeekPending = true; throttled emit('local-seek-progress', target); }
else if (Date.now() >= suppressUntil) emit('local-seek', target);
emit('presence-change');
scheduleSeekEnd();
```

`applyActions` sets `suppressUntil = now + REMOTE_SEEK_LOCKOUT_MS` once, then per action:
play/pause also set `echoKind`/`echoUntil`; `seek` calls `player.seekTo(max(0, target), true)`;
`set-rate` calls `player.setPlaybackRate(rate)`. All in `try/catch` because the provider may
be mid-rebuild; the next `room:control` tick retries.

### Watches and lifecycle

| Trigger | Action |
| --- | --- |
| `watch(scrubbing)` | On release with `scrubSeekPending`: emit `local-seek` with `mediaRef.currentTime ?? currentSec`, then `scheduleSeekEnd()` |
| `watch(props.videoId)` | New non-empty id: `mediaRef.videoId = next` when the element exists, else `cueVideo(next)` |
| `onMounted` | `resumePoll()`; assign `mediaRef.controller`; seed the adapter with `snapshotFromPlayer(null, videoId, null)` so the skin shows loadstart; `loadYouTubeApi()` then `new api.Player(...)` |
| `onUnmounted` | `pausePoll()`, `disposeSeekPreview()`, `player.destroy()`, `player = null` |

`YT.Player` options: `playerVars: { controls: 0, playsinline: 1, rel: 0, origin: window.location.origin }`
— chromeless, since the skin covers the standard controls; `modestbranding` is deprecated
and left unset.

Player events:

| Event | Action |
| --- | --- |
| `onReady` | `applyRoomRate()`, `pollPlayer()`, `volume.apply()`, `emit('ready')` |
| `onStateChange` | `onStateChange(event.data)` |
| `onPlaybackRateChange` | `syncMedia()` |
| `onApiChange` | `syncMedia()` (caption modules become available) |
| `onError` | `buffering = false`, `mediaError = 'youtube error N'`, `logTransition('error')`, presence, `syncMedia()` |

If `loadYouTubeApi()` rejects: `mediaError = 'youtube api failed to load'`, presence,
`syncMedia()`.

Exposed: `applyActions`, `getLocalState`, `getPresenceState`, `getMediaElement` — the
`RoomPlayerApi` shape, so `RoomPlayer` can use it without adaptation.

### Template

```html
<div class="youtube-iframe-box">
  <div ref="mountRef" class="absolute inset-0 [&_iframe]:size-full"></div>
  <video-player class="absolute inset-0 block">
    <custom-video-skin class="block size-full">
      <youtube-media ref="mediaRef" class="hidden"></youtube-media>
    </custom-video-skin>
  </video-player>
  <p v-if="props.remoteSeeker" class="youtube-iframe-remote">{{ props.remoteSeeker }}</p>
</div>
```

The iframe sits under the skin; the media element is `hidden` because it is a facade, not
a picture. The scrub overlay is positioned at the bottom-left with
`pointer-events-none`.

## `youtube/youtube-media.ts`

The custom element. Registered at module load:

```ts
if (typeof customElements !== 'undefined' && !customElements.get('youtube-media')) {
    customElements.define('youtube-media', YoutubeMediaElement);
}
```

### Controller contract

```ts
export interface YoutubeMediaController {
    play(): void;
    pause(): void;
    seek(seconds: number): void;
    setVolume(value01: number): void;
    setMuted(muted: boolean): void;
    setPlaybackRate(rate: number): void;
    selectQuality(id: string | null): void;
    selectCaption(code: string | null): void;
    cueVideo(videoId: string): void;
}
```

`YoutubeIframePlayer` assigns the bridge's controller to `mediaRef.controller`.

### Class shape

`class YoutubeMediaElement extends MediaAttachMixin(HTMLElement)` — the mixin is what
registers the element with the surrounding `video-player` store. Constructor builds
`videoRenditions = new YoutubeVideoRenditionList(id => controller?.selectQuality(id))` and
`textTracks = new YoutubeCaptionTrackList(code => controller?.selectCaption(code))`.

Private fields: `_videoId`, `_paused` (true), `_ended`, `_buffering`, `_currentTime`,
`_duration` (NaN), `_volume` (1), `_muted`, `_defaultMuted`, `_playbackRate` (1),
`_defaultPlaybackRate`, `_readyState`, `_error`, `_seekTarget`, `_seekStartedAt`.

Helpers `watchUrlFor(videoId)` (`https://www.youtube.com/watch?v=<id>`, empty for empty id)
and `videoIdFromSrc(src)` (youtu.be path segment, `?v=` parameter, or a bare id matching
`/^[A-Za-z0-9_-]{6,}$/`).

| Member | Kind | Behaviour |
| --- | --- | --- |
| `getMediaTarget()` | method | Returns `this` |
| `videoId` | get/set | Setter: keeps volume, muted and rate; clears `_seekTarget`; pushes `defaultYoutubeMediaSnapshot(next)` with those three preserved; calls `controller.cueVideo(next)` |
| `src` | get/set | Getter derives the watch URL; setter parses an id and delegates to `videoId` |
| `currentSrc` | get | Same as `src` |
| `readyState` | get | `_readyState` |
| `load()` | method | No-op |
| `canPlayType()` | method | Returns `''` |
| `paused`, `ended`, `seeking` | get | `_paused`, `_ended`, `_seekTarget !== null` |
| `play()` | method | Sets `_paused = false`, `_ended = false`, dispatches `play`, calls `controller.play()` |
| `pause()` | method | Sets `_paused = true`, dispatches `pause`, calls `controller.pause()` |
| `currentTime` | get/set | Setter clamps to `>= 0`, arms `_seekTarget`/`_seekStartedAt`, dispatches `seeking`, calls `controller.seek(target)` |
| `duration` | get | `_duration` |
| `volume` | get/set | Setter clamps 0..1, dispatches `volumechange`, calls `controller.setVolume` |
| `muted` | get/set | Setter dispatches `volumechange`, calls `controller.setMuted` |
| `defaultMuted`, `defaultPlaybackRate` | get/set | Stored, no dispatch |
| `playbackRate` | get/set | Setter clamps with `clampPlaybackRate`, dispatches `ratechange`, calls `controller.setPlaybackRate` |
| `playbackRateRange` | get | `{ ...YOUTUBE_RATE_RANGE }` |
| `buffered`, `seekable` | get | `undefined` (the store treats them as unknown) |
| `error` | get | `_error` |
| `setError(error)` | method | Dispatches `error` only when the error actually changed and is non-null |
| `videoWidth`, `videoHeight` | get | Active rendition's dimensions, else 0 |
| `pushSnapshot(next)` | method | See below |
| `currentSnapshot()` | private | Snapshot of current fields; quality/caption lists reported empty because they are diffed separately |

`pushSnapshot(next)`:

1. `diffMediaEvents(prev, next)` — events to dispatch, in order.
2. Copy every scalar field; adopt the error when its null-ness or code changed.
3. `videoRenditions.replace(next.qualityLevels, next.qualitySelected)` and
   `textTracks.replace(next.captionTracks, next.captionSelected)` — these dispatch their own
   list events.
4. Dispatch each diffed event on the element.
5. If a seek is outstanding and `shouldSettleSeek(target, currentTime, startedAt, now)`:
   clear `_seekTarget` and dispatch `seeked` (the store's `seek()` promise resolves).

## `youtube/youtube-media-bridge.ts`

Translates between store-facing media writes and the provider. It holds no room-sync
state; `YoutubeIframePlayer` keeps the guards.

```ts
export interface YoutubeMediaBridgeDeps {
    getPlayer: () => YTPlayer | null;
    getVideoId: () => string;
    getPlaybackRate: () => number;
    getMedia: () => YoutubeMediaElement | null;
    getMediaError: () => YoutubeMediaError | null;
    markRemoteAction: () => void;          // sets suppressUntil
    clearMediaError: () => void;
    play: () => void;                      // → setPlaying(true)
    pause: () => void;                     // → setPlaying(false)
    commitSeek: (targetSec: number) => void; // → onSeekCommit
}
```

| Member | Behaviour |
| --- | --- |
| `syncMedia()` | `media.setError(error)` then `media.pushSnapshot(snapshotFromPlayer(player, videoId, error))` |
| `applyRoomRate()` | `player.setPlaybackRate(rate)` for a finite positive rate, then `syncMedia()` |
| `cueVideo(id)` | `markRemoteAction()`, clear the error, `player.cueVideoById(id)`, `applyRoomRate()`, `syncMedia()` |
| `controller.play` / `pause` | Delegate to the component's `setPlaying` (which keeps `echoKind`/provider commands in one place) |
| `controller.seek` | Delegates to `commitSeek` |
| `controller.setVolume(0..1)` | `setVolume(Math.round(value01 * 100))`; unmutes when `value01 > 0` and the provider is muted; `syncMedia()` |
| `controller.setMuted` | Only calls `mute()`/`unMute()` when the provider state differs; `syncMedia()` |
| `controller.setPlaybackRate` | `player.setPlaybackRate(rate)`, `syncMedia()` |
| `controller.selectQuality` | `setQualityLevel(player, id)`; `syncMedia()` when it succeeded |
| `controller.selectCaption` | `setCaptionTrack(player, code)`; `syncMedia()` when it succeeded |
| `controller.cueVideo` | Same as `cueVideo(id)` |

Every provider call is wrapped in `try/catch`; failures converge on the next 500 ms poll.

## `youtube/youtube-media-state.ts`

Pure mapping from `YT.Player` to the store-facing snapshot, plus the DOM event diff. No
DOM, so it is unit-testable in the node environment.

Exports:

| Export | Meaning |
| --- | --- |
| `YoutubePlayer` | `YTPlayer \| null` |
| `YOUTUBE_RATE_RANGE` | `{ min: 0.25, max: 2 }` — the range the IFrame API honours; the store intersects its speed menu with `media.playbackRateRange` |
| `YoutubeQualitySnapshot` | `{ id, label, height }` |
| `YoutubeCaptionSnapshot` | `{ code, name }` |
| `YoutubeMediaError` | `{ code, message }` |
| `YoutubeMediaSnapshot` | All store-facing fields; `duration` may be `NaN` while unknown |
| `defaultYoutubeMediaSnapshot(videoId)` | Paused, not ended, `currentTime 0`, `duration NaN`, tone 1, `readyState 0`, empty lists |
| `qualityHeightFor(id)` | Pixel height for `hd2160`...`tiny`; `null` for `highres` and unknown ids |
| `snapshotFromPlayer(player, videoId, error?)` | The snapshot (below) |
| `clampPlaybackRate(rate)` | `1` for invalid input, else clamped to the range and rounded to 5 decimals |
| `YoutubeMediaEvent` | Event-name union |
| `diffMediaEvents(prev, next)` | Event list for a transition |
| `shouldSettleSeek(target, current, startedAt, now)` | True when `abs(current - target) <= 0.75` or 2000 ms elapsed |
| `availableRateOptions(player)` | Reported rates, clamped, de-duplicated, sorted (debug/rate surface) |

`mapReadyState(state, duration)`: buffering → 2; playing/paused/ended → 4 when the
duration is known, else 1; cued → 1 when known, else 0; anything else → 0.

`snapshotFromPlayer` mapping:

| Field | Source |
| --- | --- |
| `paused` | `!(state === playing \|\| state === buffering)` — a stall stays "not paused", like native media, so the waiting indicator keys off it |
| `ended` | `state === ended` |
| `buffering` | `state === buffering` |
| `currentTime` | `readClock(player)?.timeSec ?? 0` |
| `duration` | `readDuration(player) ?? NaN` |
| `volume` | `readVolume(player).volume / 100`, else 1 |
| `muted` | `readVolume(player)?.muted ?? false` |
| `playbackRate` | `readClock(player)?.rate ?? 1` |
| `readyState` | `mapReadyState(state, duration)` |
| `error` | the argument |
| `qualityLevels` | `readQualityLevels` levels with `qualityHeightFor` heights |
| `qualitySelected` | `readQualityLevels.selected` |
| `captionTracks` | `readCaptions` tracks |
| `captionSelected` | `readCaptions.selected` |

`diffMediaEvents` order:

1. A different `videoId` returns `['loadstart', 'emptied']` only (pipeline reset).
2. `error` when it goes null → non-null.
3. Metadata: no duration → finite duration yields `loadedmetadata` then `durationchange`;
   otherwise a changed duration yields `durationchange`.
4. `play` when paused flips true → false; `pause` for the reverse.
5. `ended` when it becomes true.
6. `waiting` when buffering starts.
7. `playing` when `!paused && !buffering && !ended` becomes true.
8. `canplay` when `readyState` crosses from `< 3` to `>= 3`.
9. `volumechange` when volume or muted changed.
10. `ratechange` when the rate changed.
11. `timeupdate` when the time changed.

## `youtube/youtube-media-lists.ts`

Iterable, indexable `EventTarget`s with stable identity across polls, so the store keeps
its listeners; writes forward to the provider, refreshes apply silently.

### `YoutubeVideoRenditionList`

| Member | Behaviour |
| --- | --- |
| constructor `(onSelect: (id \| null) => void)` | Stores the selection callback |
| `length`, `[Symbol.iterator]()` | Over the item array |
| `getRenditionById(id)` | Item or `null` |
| `selectedIndex` (get) | Index of the selected item, `-1` when none |
| `selectedIndex` (set) | `-1` → `onSelect(null)` + `setSelected(null)`; else `onSelect(item.id)` + `setSelected(item.id)`; unknown index ignored |
| `setSelected(id)` (private) | Rewrites `selected` flags; dispatches `change` when anything changed |
| `replace(levels, selected)` | Rebuilds items (with 16:9 width derived from height); dispatches `addtrack` + `removetrack` on membership change, `activechange` on membership or active change, always `change` |
| `syncIndices()` (private) | Re-creates numeric own properties so `list[0]` indexing works |

Note: in `replace`, `active` and `selected` are both set from the same `selected`
argument (`const active = selected`). Selection and "active" therefore always coincide.

### `YoutubeCaptionTrack` and `YoutubeCaptionTrackList`

`YoutubeCaptionTrack` has `kind: 'captions'`, `label`, `language`, `id = yt-caption:<code>`,
`cues = null`, a private `_mode` (`'disabled' | 'showing'`) and an `onMode` callback. The
`mode` setter ignores no-ops and otherwise calls `onMode(this)`; `setModeSilent(next)` is
used by list refreshes.

`YoutubeCaptionTrackList`:

| Member | Behaviour |
| --- | --- |
| constructor `(onSelect: (code \| null) => void)` | Binds `onTrackMode` |
| `length`, iterator, `getTrackById(id)` | List access |
| `onTrackMode(track)` (private) | Showing → `selected = track.language`, `onSelect(language)`; disabling the selected track → `selected = null`, `onSelect(null)`; always dispatches `change` |
| `replace(tracks, selected)` | Rebuilds one track per snapshot entry with silent mode; dispatches `addtrack`/`removetrack` on membership change and `change` on membership or selection change |
| `syncIndices()` (private) | Numeric indexing, like the rendition list |

Caption selection therefore travels as the provider's language code, not the app's track
id; `YoutubeCaptionTrack.id` is prefixed (`yt-caption:`) to stay distinct from app ids.

## Differences from the HTML path

| Aspect | HTML (Video.js) | YouTube |
| --- | --- | --- |
| Seek echo suppression | `remoteSeekPending` consumed by `seeked`; `seekGuardUntil` blocks remote seeks | `suppressUntil` window suppresses the reported `local-seek` after remote actions; no `seeked`-based consume |
| Play/pause echo | `takeEcho` on `play`/`pause` event | `takeEcho` in `onStateChange` |
| Buffering source | DOM `waiting`/`stalled`/`playing`/`canplay` | YT state `BUFFERING` + `readyState` mapping |
| Media element | real `<video>` (possibly in a shadow root) | `null` |
| Captions | `<track>` children + store track list | provider track list via `getOptions('captions')` |
| Quality | `selectVideoRendition` and the store's rendition list, plus `stream-change` | `setPlaybackQuality` on the provider |
| Autoplay prompt | `autoplay-blocked` → "Click to play" | none |
