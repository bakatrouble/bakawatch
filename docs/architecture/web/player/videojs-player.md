# Video.js provider (HLS and progressive)

Files: `web/app/components/player/video/VideoJsPlayer.vue` (377 lines),
`web/app/components/player/video/useVideoSource.ts` (114),
`web/app/components/player/video/useVideoJsControls.ts` (174),
`web/app/components/player/video/video-source.ts` (67).

This is the non-YouTube provider. It mounts the Video.js v10 `video-player` custom element
with the app's own Vue skin (`skin/VideoSkin.vue`) as its child, and a media element that
is either `hlsjs-video` (HLS via MSE) or a plain `<video>` (progressive).

`VideoJsPlayer` imports the custom elements for their side effect:

```ts
import '@videojs/html/media/hlsjs-video';
import '@videojs/html/video/player';
```

## Component

### Props

| Prop | Type | Default | Use |
| --- | --- | --- | --- |
| `src` | `string` | required | Source URL |
| `useHls` | `boolean` | required | Extension-based HLS flag from the page |
| `playbackRate` | `number` | required | Applied on `loadedmetadata` and on prop change |
| `streams` | `StreamChoice[]` | `[]` | Height lookup for quality pinning |
| `captions` | `CaptionChoice[]` | `[]` | Rendered as `<track>` children, labelled with their engine label (`engineLabels`, unique per item) and matched by it |
| `streamId` | `string \| null` | `null` | Chosen stream, `null` = auto/ABR |
| `caption` | `CaptionSelection` | `{ kind: 'default' }` | Three-state subtitle selection |
| `mimeType` | `string \| null` | `null` | Explicit MIME for extensionless local sources |
| `chapters` | `ChapterMark[]` | `[]` | Forwarded to the skin |
| `sponsorMarks` | `SponsorMark[]` | `[]` | Forwarded to the skin |

### Emits

`ready`, `play`, `pause`, `seeking`, `seeked`, `waiting`, `stalled`, `playing`, `canplay`,
`loadstart`, `timeupdate`, `ended`, `error`, `stream-change(id)`, `autoplay-blocked`.

All but `ready`, `stream-change`, `autoplay-blocked` and `error` are direct forwards of the
media element's DOM events in the template. `error` comes from `useVideoSource`'s
`onMediaError`; `autoplay-blocked` from `useVideoJsControls`; `ready` from
`onLoadedMetadata` (first time) and from `RoomPlayer`'s `onCanplay`.

### Exposed `VideoJsPlayerApi`

```ts
export interface VideoJsPlayerApi {
    play: () => void;
    pause: () => void;
    seek: (targetSec: number) => void;
    setPlaybackRate: (rate: number) => void;
    paused: () => boolean;
    currentTimeSec: () => number;
    playbackRateValue: () => number;
    getMediaElement: () => HTMLVideoElement | null;
    getVolumeTarget: () => PlayableMedia | null;
}
```

`getVolumeTarget` exists because HLS wraps the real `<video>` in an `<hlsjs-video>`
element. The wrapper proxies `volume`/`muted` through attribute-backed setters; writing to
the unwrapped element instead desynchronises them, after which a skin volume toggle
computes a no-op against the wrapper's stale attribute. `usePlayerVolume` therefore
targets the wrapper, while `getMediaElement` hands out the inner element for
`textTracks`, `error` and `instanceof` checks.

### Internal state

| Name | Purpose |
| --- | --- |
| `playerRef` | The `video-player` element (`HTMLElement & { store: VideoPlayerStore }`) |
| `mediaRef` | The `hlsjs-video` or `<video>` element |
| `ready` (plain `let`) | Guards the one-shot `ready` emit |
| `unsubscribe` | Store subscription undo function |
| `appliedHeight` | Last rendition height this component pinned, to tell its own pins apart from skin-menu picks |

### Functions

| Function | Behaviour | Side effects |
| --- | --- | --- |
| `isSameOriginUrl(src)` (shared `utils/wire.ts`) | Parses against `window.location.href` and compares origins; an unparseable `src` is logged and counts as cross-origin | `console.error` on a bad URL |
| `playableCaptions` (computed) | Drops tracks with empty `src` or a cross-origin `src` | none |
| `wantedCaptionLabel()` | `captionLabelForSelection(props.caption, props.captions)`: the engine label of the wanted track | none |
| `streamIdForHeight(height)` | Inverse of `heightForStreamId` over `props.streams` | none |
| `syncQuality()` | Converge the engine rendition to `props.streamId`, or adopt a skin pick | `quality.selectVideoRendition(...)`, `emit('stream-change')` |
| `syncCaptions()` | Converge the showing managed caption track to `props.caption` | `text.selectSubtitlesTrack(...)` |
| `onStoreChange()` | `syncQuality()` + `syncCaptions()` | – |
| `onLoadedMetadata()` | Applies the room rate, emits `ready` once, re-runs `onStoreChange` | `media.playbackRate` write |
| `getVolumeTarget()` | Returns `mediaRef` | none |

Caption tracks are filtered for origin because the server still puts raw upstream URLs on
the wire (for example `youtube.com/api/timedtext`, which sends no CORS headers); handing
one to a `<track>` element fails the fetch. Skipped tracks stay out of the player until
they are proxied.

`syncQuality()` decision order:

```mermaid
flowchart TD
    A["store changed"] --> B{"HLS media and quality feature present?"}
    B -->|no| Z["return"]
    B -->|yes| C{"a rendition is selected and its height differs from appliedHeight?"}
    C -->|yes| D["adopt: appliedHeight = selected.height; emit stream-change for that height"]
    C -->|no| E{"wanted height equals appliedHeight?"}
    E -->|yes| Z
    E -->|no| F{"wanted height found in rendition list?"}
    F -->|yes| G["selectVideoRendition(match.id)"]
    F -->|no| H["selectVideoRendition('auto')"]
    G --> I["appliedHeight = wanted"]
    H --> I
```

The "adopt" branch is how a skin-menu quality pick reaches the room: the engine changes,
the store notifies, this component sees a selected rendition it did not pin, and emits
`stream-change` with the matching stream id so the page persists the preference. `auto`
releases the pin so ABR decides again.

`syncCaptions()` only manages tracks whose engine labels are in `props.captions` (the managed
set is `engineLabels(props.captions)`, so a same-named pair is never confused); in-manifest
tracks the server did not list are left alone. A wanted track with no engine entry yet
(cross-origin skipped, or cues still loading) waits for the next store update.

### Watch and lifecycle

| Trigger | Action |
| --- | --- |
| `onMounted` | Subscribe to `player.store`; `applySource()` |
| `watch(mediaRef)` | `applySource()` when the element appears (engine flip remounts it) |
| `watch(props.src)` | `applySource()` |
| `watch(props.useHls)` | `applySource()` |
| `watch(props.playbackRate)` | `setPlaybackRate(next)` |
| `watch([streams, streamId])` | `syncQuality()` |
| `watch([captions, caption])` | `syncCaptions()` |
| `onBeforeUnmount` | `ready = false`, `cancel()` the in-flight source load, unsubscribe |

### Template

```html
<div class="video-player-frame size-full bg-black">
  <video-player ref="playerRef" class="block size-full">
    <custom-video-skin class="block size-full" :chapters :sponsor-marks>
      <component :is="isHlsMedia ? 'hlsjs-video' : 'video'"
                 ref="mediaRef" playsinline preload="auto"
                 :crossorigin="crossOrigin ? 'anonymous' : undefined" ...>
        <track v-for="track in playableCaptions" ... />
      </component>
    </custom-video-skin>
  </video-player>
</div>
```

`crossorigin` is only set for progressive cross-origin sources; MSE sources read the same
either way and are not put in CORS mode.

## `useVideoSource.ts`

Owns source resolution, engine choice, the CORS mode and its one-shot fallback.

```ts
export interface HlsJsMedia extends PlayableMedia {
    source: { src: string; type?: string } | null;
}
export interface VideoSourceOptions {
    src: () => string;
    useHls: () => boolean;
    mimeType: () => string | null;
    media: () => PlayableMedia | null;
    onError: () => void;
    onResolving?: () => void;   // proxy source whose upstream link expired (409)
    pageOrigin?: string;   // defaults to window.location.origin
    fetchImpl?: typeof fetch;   // status probe for proxy sources; defaults to fetch
}
```

Returns `{ isHlsMedia, crossOrigin, applySource, onMediaError, cancel }`.

| Member / function | Type | Behaviour |
| --- | --- | --- |
| `isHlsMedia` | `Ref<boolean>` | Which element tag the template renders; initialised from `useHls()` and re-derived on every `applySource()`; drives a remount when it flips |
| `crossOrigin` | `Ref<boolean>` | Whether the element carries `crossorigin="anonymous"` |
| `wantsCrossOrigin(src)` (internal) | – | False for the source that already refused CORS, else `isCrossOriginSource(src, pageOrigin)` |
| `applySource()` | – | Resolves the source, flips the engine/CORS with `nextTick()` waits, then assigns |
| `onMediaError()` | – | Retries once without CORS mode; a `/api/media/proxy/` source goes to the status probe below; anything else calls `options.onError()` |
| `cancel()` | – | Bumps the sequence so an in-flight load is discarded; clears any resolve wait |

Proxy sources and expired links: on an element error for a `/api/media/proxy/` source, the
probe sends a one-byte `GET` (`Range: bytes=0-0`, body dropped). A `409` (`upstream_expired`,
the server is re-resolving the item) calls `options.onResolving()` and starts a
`RESOLVING_TIMEOUT_MS` (30 s) timer. The timer's `options.onError()` runs only if no new
source arrives first; `applySource()` on a different source clears the wait. Any other probe
answer, or a network failure, calls `options.onError()` straight away.

The room player maps `onResolving` to a "Resolving..." progress toast (`room-resolving`), dismisses
the engine's error dialog, and reports nothing to the room. The toast clears on `loadstart`,
on recovered playback, or on error.

`applySource()` step by step:

```mermaid
flowchart TD
    A["applySource()"] --> B{"src empty?"}
    B -->|yes| Z["cancel(): bump sequence, return"]
    B -->|no| C["seq = ++sourceSeq"]
    C --> D["await sourceForLoaded(src, useHls, mimeType)"]
    D --> E{"seq still current?"}
    E -->|no| Z
    E -->|yes| F{"hls = useHls OR isHlsMime(type) differs from current?"}
    F -->|yes| G["set isHlsMedia; await nextTick; recheck seq"]
    F -->|no| H["cors = not hls and wantsCrossOrigin(src)"]
    G --> H
    H --> I{"cors differs from current?"}
    I -->|yes| J["set crossOrigin; await nextTick; recheck seq"]
    I -->|no| K["media = options.media()"]
    J --> K
    K --> L{"media present?"}
    L -->|no| Z
    L -->|yes| M{"isHlsMedia?"}
    M -->|yes| N["media.source = {src, type}"]
    M -->|no| O["media.src = src"]
```

The `nextTick()` waits exist because the attribute and the element tag must be in place
before the source is assigned; flipping `isHlsMedia` replaces the element, so a
`watch(mediaRef)` in the component calls `applySource()` again.

CORS fallback: a source that fails to load while `crossorigin` is set is retried once
without the attribute (the attribute is removed first), and `corsRejectedFor` remembers it
so the retry does not re-add CORS. The reason for CORS at all is that the room's ambient
glow samples frames from the element, which needs untainted frames.

## `useVideoJsControls.ts`

Playback primitives over the mounted element; the component keeps mount/dispose ownership.

```ts
export interface PlayableMedia extends HTMLElement {
    play(): Promise<void>;
    pause(): void;
    muted: boolean;
    volume: number;
    paused: boolean;
    currentTime: number;
    playbackRate: number;
}
export function useVideoJsControls(
    getMedia: () => PlayableMedia | null,
    notifyAutoplayBlocked: () => void,
)
```

| Function | Behaviour |
| --- | --- |
| `isNotAllowed(error)` | `error.name === 'NotAllowedError'` |
| `play()` | Calls `media.play()`; on `NotAllowedError` marks an automatic mute (if not already muted), sets `media.muted = true`, retries once; a second refusal calls `reportRefused()` |
| `reportRefused()` | Awaits `readAutoplaySignal()`; `'allowed'` → one more `play()` and no prompt; otherwise `notifyAutoplayBlocked()` |
| `pause()`, `seek(sec)`, `setPlaybackRate(rate)` | Clamped/direct writes; all wrapped in `try` because the element may be mid-rebuild |
| `paused()`, `currentTimeSec()`, `playbackRateValue()` | Safe reads with fallbacks (`true`, `0`, `1`) |
| `getMediaElement()` | The element itself when it is an `HTMLVideoElement`, else `media.shadowRoot.querySelector('video')` (the `<hlsjs-video>` internals) |

Side effects: writes `media.muted`, `media.currentTime`, `media.playbackRate`; calls
`markAutomaticMute(media)` so the saved-volume listener skips the browser-caused
`volumechange` (see `player-runtime.md`).

`setPlaybackRate` rejects non-finite or non-positive rates. `seek` clamps to `>= 0`.

## `video-source.ts`

Pure helpers, no DOM or player access.

| Export | Inputs | Behaviour |
| --- | --- | --- |
| `LoadedSource` | – | `{ src: string; type?: string }` |
| `sourceFor(src, hls, mimeType)` | – | HLS → `type: 'application/x-mpegURL'`; progressive → the given MIME when set, else no type |
| `proxyContentType(src)` | URL | `fetch(src, { method: 'HEAD', credentials: 'same-origin' })`, reads `content-type` without parameters, accepts `video/*`, `audio/*`, `application/vnd.apple.mpegurl`, `application/x-mpegurl`; `null` on anything else |
| `sourceForLoaded(src, hls, mimeType)` | – | Returns `sourceFor(...)` directly unless the URL starts with `/api/media/proxy/` and has neither the HLS flag nor a MIME; then probes with `proxyContentType` |
| `isHlsMime(type)` | MIME | True for `application/vnd.apple.mpegurl` and `application/x-mpegurl` (case-insensitive, parameters stripped) |
| `isCrossOriginSource(src, pageOrigin)` | – | False for empty, `blob:` and `data:` sources; otherwise compares `new URL(src, pageOrigin).origin` |

`sourceForLoaded` is what lets an extensionless proxy URL that actually returns an HLS
manifest be played: the probe reports the manifest MIME, `useVideoSource` sees
`isHlsMime(type)` and switches to the `hlsjs-video` engine.

## Consumers

- `RoomPlayer.vue` mounts it, maps its events via `useRoomPlayerMediaEvents`, and adapts
  the exposed handle through `useRoomPlayerSync.videoJsApi`.
- `usePlayerVolume` in `RoomPlayer.vue` targets `getVolumeTarget()`.
- `RoomStage.vue` samples frames from `getMediaElement()` for the ambient glow, which is
  why the CORS path exists.
