# Room player components

Files: `web/src/components/player/RoomPlayer.vue`,
`web/src/components/player/RoomPointerLayer.vue`,
`web/src/components/player/room/room-player-types.ts`.

`RoomPlayer.vue` is the single entry point the pages mount. It picks a provider, applies
the corrections the room page computed, and forwards every local media signal upward.
It holds no room state of its own.

## Component tree

```mermaid
flowchart TD
    RP["RoomPlayer.vue"]
    RP -->|"youtubeVideoId !== null"| YT["YoutubeIframePlayer.vue"]
    RP -->|"else"| VJS["VideoJsPlayer.vue"]
    YT --> SKIN1["skin/VideoSkin.vue"]
    YT --> YM["youtube-media element (custom element)"]
    VJS --> SKIN2["skin/VideoSkin.vue"]
    SKIN2 --> SCTL["SkinControlBar.vue"]
    SKIN2 --> SCC["SkinCenterControls.vue"]
    SKIN2 --> SOV["SkinOverlays.vue"]
    SKIN2 --> SSUB["SkinSubtitles.vue"]
    SKIN2 --> SFB["SkinFeedback.vue"]
    SKIN2 --> SSDLG["SkinSubtitleStyleDialog.vue"]
    SCTL --> C1["SkinPlayButton.vue"]
    SCTL --> C2["SkinVolumeControl.vue"]
    SCTL --> C3["SkinTimeDisplay.vue x3"]
    SCTL --> C4["SkinTimeSlider.vue"]
    SCTL --> C5["SkinCaptionsButton.vue"]
    SCTL --> C6["SkinSettingsMenu.vue"]
    SCTL --> C7["SkinSponsorSkip.vue"]
    SCTL --> C8["SkinTopControls.vue"]
    SCC --> C1
    SFB --> IND["SkinIndicator.vue"]
    RP --> RPL["RoomPointerLayer.vue"]
```

`RoomPointerLayer` is a sibling of the provider, not a child: it resolves the player box
(`.room-player-box`) as its parent element, attaches pointer listeners there, and draws
over it.

## `RoomPlayer.vue`

### Props

| Prop | Type | Default | Purpose |
| --- | --- | --- | --- |
| `src` | `string` | required | Playable URL passed to the Video.js path |
| `useHls` | `boolean` | required | Extension-based HLS decision from the page |
| `playbackRate` | `number` | required | Room rate; forwarded to either provider |
| `remoteSeeker` | `string \| null` | – | Text of another viewer's live scrub, drawn as an overlay |
| `remotePointers` | `RemotePointerView[]` | – | Other viewers' pointers from `stores/room-pointers` |
| `youtubeIframe` | `boolean` | – | Enables the IFrame path |
| `sourceUrl` | `string` | – | Original item URL, used for YouTube id extraction |
| `streams` | `StreamChoice[]` | `[]` | Stream variants (quality pinning) |
| `captions` | `CaptionChoice[]` | `[]` | Caption tracks |
| `streamId` | `string \| null` | `null` | Chosen stream, `null` = auto |
| `caption` | `CaptionSelection` | `{ kind: 'default' }` | Three-state subtitle choice |
| `mimeType` | `string \| null` | `null` | MIME for extensionless local sources |
| `chapters` | `ChapterMark[]` | `[]` | Seekbar chapter segments |
| `sponsorMarks` | `SponsorMark[]` | `[]` | Seekbar SponsorBlock segments |
| `advanceOnEnded` | `string \| null` | `null` | Ended item's id when the queue should advance |
| `roomId` | `string \| null` | – | Attached to `player.transition` telemetry |
| `itemId` | `string \| null` | `null` | Attached to `player.buffer` telemetry |

`streams` and `captions` are only used by the Video.js path; the YouTube path ignores
them.

### Emits

Taken from `RoomPlayerEmits` in `room/room-player-types.ts`:

| Event | Payload | Emitted when |
| --- | --- | --- |
| `ready` | – | Provider ready, and again on `canplay` from the HTML path |
| `local-play` | – | The viewer started playback (not an echo) |
| `local-pause` | – | The viewer paused (not an echo, not after `ended`, source attached) |
| `local-seek` | `positionSec` | Final position of a viewer seek or of `ended` without advance |
| `local-seek-progress` | `positionSec` | Throttled in-progress seek while scrubbing |
| `local-ended` | `itemId` | End of media when `advanceOnEnded` is set |
| `presence-change` | – | Any state change the presence heartbeat should read now |
| `seek-preview` | `active`, `targetMs \| null` | Scrub preview start/update/end |
| `cursor-point` | `active`, `x?`, `y?` | This viewer's shared pointer |
| `stream-change` | `id \| null` | A skin-menu quality pick to persist as the stream choice |

`RoomPlayer` forwards provider events nearly one-to-one. On the YouTube path it forwards
`$emit` calls directly from the template; on the Video.js path it binds the handlers
returned by `useRoomPlayerMediaEvents`.

### Exposed API

`defineExpose({ applyActions, getLocalState, getPresenceState, getMediaElement })` — the
`RoomPlayerApi` shape. Each function delegates to `activePlayer`:

```ts
const activePlayer = computed<RoomPlayerApi | null>(() => {
    if (youtubeVideoId.value !== null) return youtubePlayer.value;
    const handle = player.value;
    return handle ? sync.videoJsApi(handle) : null;
});
```

`getMediaElement()` returns `null` on the YouTube path even though the child exposes
`getMediaElement` (which also returns `null`).

### Stores and composables

| Used | Role |
| --- | --- |
| `usePlayerVolume(() => player.value?.getVolumeTarget() ?? null)` | Device volume/mute applied on load, saved on change (Video.js path only) |
| `useRoomPlayerSync` | Guards, buffers, snapshots, `VideoJsPlayerApi` → `RoomPlayerApi` adapter |
| `useRoomPlayerMediaEvents` | Maps Video.js element events to `local-*` emits and presence nudges |
| `installMediaDebugLog()` | Installs the one capture-phase console logger (called at setup) |

`installMediaDebugLog()` is called during `setup`, so the document capture listener is
installed on the first `RoomPlayer` mount of the page module load; the function itself is
idempotent.

### Template structure

```html
<div class="room-player-box">
  <youtube-iframe-player v-if="youtubeVideoId !== null" … />
  <video-js-player v-else … />
  <room-pointer-layer :native="youtubeVideoId === null" … />
  <p v-if="props.remoteSeeker" class="room-player-remote">{{ props.remoteSeeker }}</p>
  <button v-if="autoplayBlocked && youtubeVideoId === null" @click="resumeFromPrompt">Click to play</button>
</div>
```

The click-to-play button only exists on the Video.js path: `autoplayBlocked` is set by
`onAutoplayBlocked` from the Video.js `autoplay-blocked` event. The YouTube path has no
equivalent prompt in this component.

## Provider selection

Only one condition decides the provider: `props.youtubeIframe === true` plus a
successfully extracted video id from `props.sourceUrl ?? props.src`.

```mermaid
flowchart TD
    A["RoomPlayer mounts"] --> B{"props.youtubeIframe === true ?"}
    B -->|no| V["youtubeVideoId = null"]
    B -->|yes| C["extractYouTubeVideoId(sourceUrl ?? src)"]
    C -->|"string id"| D["youtubeVideoId = id"]
    C -->|"null"| V
    D --> E["render YoutubeIframePlayer"]
    V --> F["render VideoJsPlayer"]
    E --> G["activePlayer = youtubePlayer ref"]
    F --> H["activePlayer = sync.videoJsApi(player)"]
    G --> I["getMediaElement returns null"]
    H --> J["getMediaElement returns the inner video element"]
```

Consequences of the choice:

- `useHls`, `src`, `streams`, `captions`, `streamId`, `caption`, `mimeType` and `chapters`
  are only bound to `VideoJsPlayer`. The YouTube path receives `videoId`, `playbackRate`,
  `remoteSeeker`, `advanceOnEnded` and `roomId`.
- `applyActions`, `getLocalState` and `getPresenceState` are implemented separately in each
  provider; `RoomPlayer` treats them alike.
- The room pointer layer is disabled over the iframe (`:native="false"`): no pointer is
  sent or drawn there.

Callers: `RoomPlayerArea.vue` (room page) passes every prop; `pages/Embed.vue` and
`pages/Player.vue` mount `RoomPlayer` with the subset they have and never pass
`youtubeIframe`, so those surfaces never take the iframe path.

## `RoomPointerLayer.vue`

Draws the shared pointer (`cursor:point`, SYNC-270) over the player box.

| Item | Detail |
| --- | --- |
| Props | `native: boolean` (false over the iframe), `remotePointers: RemotePointerView[]` |
| Emits | `cursor-point(active, x?, y?)` |
| Store | `useDevicePrefsStore` for `pointerSharing`, `pointerActivation`, `pointerKey` |
| Composables | `useElementSize` on the box, `useCursorPointer` for hold/track/send |
| Children | none |

Mechanics:

1. `rootRef` resolves its `parentElement` into `box` (the `.room-player-box`).
2. `useElementSize(box)` gives the stage size; `video` holds `videoWidth`/`videoHeight`
   read from `box.querySelector('video')`.
3. `picture = pictureRect(width, height, video.width, video.height)` — the letterboxed
   picture rect. All coordinates are relative to this rect, not the box.
4. `loadedmetadata` and `resize` are attached in the capture phase on the box (media
   events do not bubble) and refresh the video size.
5. `useCursorPointer` is enabled only when `props.native && devicePrefs.pointerSharing`;
   it calls back through `emit('cursor-point', active, x, y)`.
6. `watch(local)` toggles the `cursor-hidden` class on the box, which a `:global` rule
   turns into `cursor: none` for the box and its descendants.
7. `markers` maps `remotePointers` through `fromNormalized` to pixels; `localMarker` does
   the same for this viewer's own hold.

Template: markers with `left`/`top` in px and `opacity` from the store view; the local
marker has no name label and uses `pointer-dot-local`. The layer is
`pointer-events-none absolute inset-0 z-1`, so it never steals clicks from the skin.

## `room/room-player-types.ts`

```ts
export interface RoomPlayerApi {
    applyActions: (actions: SyncAction[]) => void;
    getLocalState: () => LocalPlayback | null;
    getPresenceState: () => PresenceSnapshot | null;
    getMediaElement: () => HTMLVideoElement | null;
}
export type RoomPlayerEcho = 'play' | 'pause';
export interface RoomPlayerEmits { … }
```

Notes:

- `RoomPlayerEcho` is the echo-guard vocabulary: only play and pause produce an echo;
  seeks use `remoteSeekPending` instead, rate changes are never echoed.
- `RoomPlayerApi` is the contract `stores/room.ts`, `usePresenceReporter` and
  `useViewerMediaPreferences` address. `RoomPlayerArea.vue` exposes
  `getPlayer(): RoomPlayerApi | null` for them.
- `RoomPlayerEmits` is callable-style (`(e: 'local-seek', positionSec: number): void`), so
  `useRoomPlayerMediaEvents` can call the emit function directly.
