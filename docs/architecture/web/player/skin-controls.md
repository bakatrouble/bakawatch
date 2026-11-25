# Skin controls

Files: `web/src/components/player/skin/SkinControlBar.vue` (164 lines),
`SkinCenterControls.vue` (146), `SkinPlayButton.vue` (124), `SkinTimeSlider.vue` (317),
`SkinTimeDisplay.vue` (130), `SkinVolumeControl.vue` (245),
`SkinCaptionsButton.vue` (94), `SkinSponsorSkip.vue` (96),
`SkinTopControls.vue` (197), and the shared helper module `usePlayerSkin.ts` (164).

Every control here subscribes to the `video-player` store itself
(`findPlayerStore` → `store.subscribe`) and writes through the store's feature selectors.
None of them talks to the media element directly, and none of them sends room messages: a
seek done through the store becomes a media `seeking`/`seeked` event, which the provider
maps to `local-seek`, which the page turns into a `playback:seek` frame.

## `usePlayerSkin.ts` — shared helpers

| Export | Behaviour |
| --- | --- |
| `PlayerHost` | `HTMLElement & { readonly store: VideoPlayerStore }` |
| `findPlayerStore(root)` | `root.closest('video-player')?.store`, `null` on any failure |
| `dismissPlayerError(root)` | `selectError(store.state)?.dismissError()` — clears the engine error dialog left by a failed load that later recovered |
| `formatTime(seconds, guide)` | `m:ss`, `mm:ss` when the guide is ≥ 10 min, `h:mm:ss` when either has hours; negative input keeps a leading `-`; non-finite → `0:00` |
| `SEEK_STEP` | `10` (seconds) |
| `VOLUME_STEP` | `0.05` |
| `togglePausedAction(store)` | Play when `(paused && !autoplaying) || ended`, else pause |
| `toggleMutedAction(store)` | `setMuted(!(muted || volume === 0))` |
| `seekByAction(store, seconds)` | `time.seek(time.currentTime + seconds)` |
| `seekToAction(store, seconds)` | `time.seek(max(0, seconds))` |
| `setVolumeAction(store, value)` | `vol.setVolume` clamped to 0..1 |
| `setPlaybackRateAction(store, rate)` | `selectPlaybackRate(...).setPlaybackRate(rate)` |
| `toggleSubtitlesAction(store)` | `selectTextTrack(...).toggleSubtitles()` |

All actions no-op when the store or the selector is missing, and swallow throws (the
engine may be mid-rebuild). `formatTime` is the only formatter used by the control bar,
tooltips excluded.

## `SkinControlBar.vue`

### Props / emits

| Prop | Type | Default | Read in template |
| --- | --- | --- | --- |
| `visible` | `boolean` | `true` | yes (scrim and fade classes) |
| `started` | `boolean` | `false` | yes (`invisible` before first playback) |
| `narrow` | `boolean` | `false` | yes (splits into two pills) |
| `lt200` | `boolean` | `false` | yes (hides time values, slider, skip) |
| `lt240` | `boolean` | `false` | yes (extra right padding, tiny settings trigger) |
| `lt280` | `boolean` | `false` | declared, not read |
| `lt360` | `boolean` | `false` | declared, not read |
| `lt384` | `boolean` | `false` | yes (hides remaining time and chapter title) |
| `lt480` | `boolean` | `false` | declared, not read |
| `fullscreenSupported` | `boolean` | `false` | forwarded to `SkinTopControls` |
| `isFullscreen` | `boolean` | `false` | forwarded to `SkinTopControls` |
| `chapters` | `ChapterMark[]` | `[]` | slider + chapter display when `length > 1` |
| `sponsorMarks` | `SponsorMark[]` | `[]` | slider + skip button |

Emits: `toggle-fullscreen`, `menu-open(open)`, `poke` (also emitted on `pointermove` over
the bar so the controls stay visible).

### Layout

```mermaid
flowchart TD
    BAR["SkinControlBar (div.contents, pointermove → poke)"]
    BAR --> SCRIM["scrim layers (bottom gradient, plus top gradient when narrow)"]
    BAR --> CONTENT["content wrapper"]
    CONTENT -->|"wide"| WIDE["one pill: play, volume, middle group, captions, settings, top controls"]
    CONTENT -->|"narrow"| NB["bottom pill: play, volume, middle group, settings"]
    CONTENT -->|"narrow"| NT["top-right pill: top controls"]
    WIDE --> MID["middle group: current time, chapter title, time slider, sponsor skip, remaining time"]
    NB --> MID
```

`SURFACE_BG` is a constant class string rendered as a sibling layer **behind** the pill
content, not on the pill itself: a `backdrop-filter` ancestor cancels `backdrop-filter` on
nested popups in Chromium, which would strip the blur from the settings menu, the volume
popover and the tooltips.

Behaviour notes:

- Before first playback (`started === false`) the content is `invisible opacity-0`; it is
  present but not shown, which keeps store lookups and tooltips mounted.
- When `started && !visible` the content fades, shrinks, translates and (fine pointers)
  blurs, and becomes `pointer-events-none`.
- `lt200` also sets `flex-none px-0` on the middle group and hides the time values,
  the slider and the skip button with arbitrary descendant selectors.

Children: `SkinPlayButton`, `SkinVolumeControl`, `SkinTimeDisplay` (`current`, `chapter`,
`remaining`), `SkinTimeSlider`, `SkinSponsorSkip`, `SkinCaptionsButton` (wide only),
`SkinSettingsMenu`, `SkinTopControls`.

## `SkinCenterControls.vue`

| Item | Detail |
| --- | --- |
| Props | `visible` (default true), `menuOpen` (false), `coarse` (false), `compact` (false) |
| Emits | none |
| Store reads | `selectPlayback`: `started`, `waiting` |
| Children | `SkinPlayButton` (with `center`), two seek buttons when `coarse` |

`visible` and `menuOpen` are declared and defaulted but not referenced by the template or
the logic; visibility is derived from the store instead:

```ts
const showPlay = computed(() => !started.value || props.coarse);
const centerShown = computed(() => showPlay.value && !buffering.value);
```

On fine pointers the big button only appears before playback starts; afterwards pause and
resume are communicated by the flashing indicator. On coarse pointers the centre keeps the
play button and adds ±10 s seek buttons (`seekByAction(store, ∓SEEK_STEP)`). The cluster is
`pointer-events-none`; only the buttons re-enable pointer events, and they are disabled
when `centerShown` is false.

## `SkinPlayButton.vue`

| Item | Detail |
| --- | --- |
| Props | `center` (false), `compact` (false) |
| Emits | `activate` |
| Composables | `usePlaybackRights` → `canControl` |
| Children | `SkinTooltip` (bar variant only, `shortcut="Space"`) |
| Store reads | `selectPlayback`: `paused`, `ended`, `started` |
| Store writes | `togglePausedAction` |

Three icons are stacked and cross-faded by state: `restart` when ended, `play` when not
started or paused, `pause` when started and playing. `aria-label` follows the same states
(`Replay`/`Play`/`Pause`). The outer span uses `v-show="canControl"` — not `v-if`, because
the store lookup needs the button element to stay mounted for `findPlayerStore`.
`emit('activate')` is declared, but no parent binds it; `SkinControlBar` and
`SkinCenterControls` mount the button without a listener.

## `SkinTimeSlider.vue`

| Item | Detail |
| --- | --- |
| Props | `chapters` (`[]`), `sponsorMarks` (`[]`) |
| Emits | none |
| Composables | `usePlaybackRights` (`canControl`) |
| Shared state | `scrubbing` from `web/src/player/scrubbing.ts` — **written here** |
| Store reads | `selectTime` (`currentTime`, `duration`), `selectBuffer` (`buffered` ranges) |
| Store writes | `seekToAction` |
| Children | none (pure markup) |

Computed layout:

| Computed | Derivation |
| --- | --- |
| `fillPercent` | `currentTime / duration * 100`, clamped, 0 when the duration is unknown |
| `pointerTime` | `pointerPercent * duration` |
| `displaySeconds` | drag position while `dragging`, else media time |
| `displayPercent` | drag percentage while `dragging`, else `fillPercent` |
| `segments` | `seekSegments(chapters, duration)` — one whole-width segment without chapters |
| `segmented` | `segments.length > 1` |
| `hoveredSegment` | `segmentIndexAt(segments, pointerPercent * 100)` while pointing or dragging |
| `sponsorBars` | `sponsorMarkStyle(mark, duration)` per mark, dropping nulls |
| `previewText` | sponsor segment label under the pointer, else `previewLabel(chapters, time, formatTime(...))` |

Pointer handling:

| Handler | Behaviour |
| --- | --- |
| `onPointerDown` | Ignored unless primary button and `canControl`; sets `dragging`, sets `scrubbing.value = true`, seeks immediately, captures the pointer |
| `onPointerMove` | Updates `pointerPercent`/`pointing`; seeks continuously while dragging |
| `onPointerUp` | `dragging = false`, `scrubbing.value = false`, updates the pointer percent |
| `onPointerLeave` | `pointing = false`; resets the pointer percent to 0 when not dragging |
| `onKeyDown` | Arrow ±1 s, PageUp/PageDown ±10 s, Home/End; all gated by `canControl`; `preventDefault` + `stopPropagation` |

Because the seek goes through the store on every move, the media element fires repeated
`seeking` events; the provider throttles what reaches the room (see `room-sync.md`), and
`scrubbing` is what makes the final position a single `local-seek` instead of many.

ARIA: `role="slider"`, `aria-label="Seek"`, `aria-valuemin=0`, `aria-valuemax=duration`,
`aria-valuenow=currentTime`, `aria-valuetext="m:ss of m:ss"`, `tabindex=0`.

Visual layers: one segment element per chapter with rail, buffered and fill widths from
`coveredWithin(segment, …)`; sponsor bars absolutely positioned; thumb and pointer dots;
hover preview bubble above the track.

## `SkinTimeDisplay.vue`

| Item | Detail |
| --- | --- |
| Props | `part: 'current' \| 'remaining' \| 'chapter'` (required), `chapters` (`[]`) |
| Emits | none |
| Store reads | `selectTime`, `selectBuffer` (`seekable` as a fallback range end) |
| Store writes | `seekToAction` (chapter click) |
| Children | none |

Three template branches for the same `rootRef`:

- `current` — span with `formatTime(currentTime, duration)`.
- `chapter` — button with the title of the chapter at the playhead (`chapterIndexAt` +
  `chapterLabel`), hidden when none, tooltip via `title`, click seeks to `startSec`.
- `remaining` (default) — button showing `currentTime - rangeEnd` by default and
  `rangeEnd` after a click (`showDuration`), with an `aria-label` that switches between
  "Show remaining time" and "Show duration".

`rangeEnd` is the duration when known, else the last seekable range end, else 0 (live and
unknown-duration sources).

## `SkinVolumeControl.vue`

| Item | Detail |
| --- | --- |
| Props | none |
| Emits | none |
| Store reads | `selectVolume`: `volume`, `muted` |
| Store writes | `setVolumeAction`, `toggleMutedAction` |
| Children | `SkinIcon` only |

| Function | Behaviour | Timers |
| --- | --- | --- |
| `refresh()` | Reads volume/muted (muted also when volume is 0) | – |
| `level()` | `off`/`low`/`high` for the icon choice | – |
| `onMuteClick()` | `toggleMutedAction` | – |
| `scheduleOpen()` | Opens the popover after hovering for 200 ms | 200 ms timeout |
| `scheduleClose()` | Closes 100 ms after leaving, unless dragging | 100 ms timeout |
| `sliderPercent(event)` | Vertical position mapped to 0..1 (top = 1) | – |
| `onSliderDown` | Primary button only; `dragging`, immediate set, pointer capture | – |
| `onSliderMove` | Sets volume while dragging | – |
| `onSliderUp` | Ends the drag | – |
| `onSliderKeyDown` | Arrow ±0.05, Home 0, End 1; `preventDefault` + `stopPropagation` | – |

Both timers are cleared on unmount. The slider is `role="slider"` with
`aria-valuenow` computed from `muted ? 0 : volume`.

## `SkinCaptionsButton.vue`

| Item | Detail |
| --- | --- |
| Props | none |
| Emits | none |
| Store reads | `selectTextTrack`: `textTrackList` filtered to `captions`/`subtitles`, `subtitlesShowing` |
| Store writes | `toggleSubtitlesAction` |
| Shared state | `requestCaptionPick` from `web/src/player/caption-choices.ts` |

`available` hides the button when the store has no caption tracks (the component renders a
hidden `<span>` so `rootRef` still exists). `onToggle` toggles through the store — this is
what keeps the YouTube adapter's track list responding — and then reports the pick
(`{kind:'off'}` when currently active, else `{kind:'on'}`) so the preferences composable
records the viewer's choice.

## `SkinSponsorSkip.vue`

| Item | Detail |
| --- | --- |
| Props | `marks` (`SponsorMark[]`, `[]`) |
| Emits | none |
| Composables | `usePlaybackRights` (`canControl`) |
| Store reads | `selectTime.currentTime` |
| Store writes | `seekToAction` |

`shownMark` is the `show`-mode segment containing the playhead, and only when the viewer
may control playback; `skip`-mode segments are handled by the server, `off` segments never
reach the component. The button seeks to `mark.endSec`, which the room follows like any
other seek. Tooltip text is `"<Category>: skip to the end of the segment"`.

## `SkinTopControls.vue`

| Item | Detail |
| --- | --- |
| Props | `isFullscreen` (false), `fullscreenSupported` (false) |
| Emits | `toggle-fullscreen` |
| Store reads | `selectPiP` (`isPictureInPicture`, `pictureInPictureAvailability`), `selectRemotePlayback` (`remotePlaybackAvailability`, `remotePlaybackState`) |
| Store writes | PiP request/exit, `promptRemotePlayback` |
| Children | `SkinTooltip` per button |

| Button | Visibility | Action |
| --- | --- | --- |
| Cast | only when `globalThis.chrome` exists | `promptRemotePlayback()`; disabled with `cursor-not-allowed opacity-50` when the store reports the feature unavailable |
| PiP | only when `pictureInPictureAvailability === 'available'` | request/exit PiP; tooltip shortcut `I` |
| Fullscreen | only when `fullscreenSupported` | emits `toggle-fullscreen`; tooltip shortcut `F` |

`isChrome` is a Chrome-family heuristic (presence of `globalThis.chrome`), because remote
playback availability alone would offer the cast button where no picker exists.
`airplaySupported` is probed on mount (`document.querySelector('video')` having a
`webkitShowPlaybackTargetPicker` function) but no AirPlay button is rendered from it; the
value is currently unused.
