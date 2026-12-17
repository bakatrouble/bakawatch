# Skin root and input handling

Files: `web/app/components/player/skin/VideoSkin.vue` (270 lines),
`web/app/components/player/skin/SkinFeedback.vue` (58),
`web/app/components/player/skin/SkinIndicator.vue` (75),
`web/app/components/player/skin/useSkinFeedback.ts` (60),
`web/app/components/player/skin/useSkinShortcuts.ts` (279),
`web/app/components/player/skin/useSkinGestures.ts` (113).

`VideoSkin.vue` is the app's replacement for the packaged Video.js video skin: a Vue and
Tailwind tree that renders the same features the packaged skin does, inside the
`video-player` element that owns the store. `SkinFeedback.vue` is the input and
announcement layer: keyboard shortcuts, pointer gestures, the screen-reader status line
and the flashing indicator.

## `VideoSkin.vue`

### Props and exposed API

| Prop | Type | Default | Use |
| --- | --- | --- | --- |
| `chapters` | `ChapterMark[]` | `[]` | Passed to the control bar (`SkinControlBar` → `SkinTimeSlider`, `SkinTimeDisplay`) |
| `sponsorMarks` | `SponsorMark[]` | `[]` | Passed to the control bar (seekbar bars, skip button) |

`defineExpose({ toggleFullscreen, menuOpen, visible })`.

### Custom element registration

```ts
if (!customElements.get('media-container')) {
    customElements.define('media-container', ContainerElement);
}
```

`ContainerElement` (from `@videojs/html`) registers itself with the player and runs the
controls feature: pointer-activity tracking, the idle timer, and publishing
`controlsVisible` into the store.

### Internal state

| Name | Meaning |
| --- | --- |
| `rootRef` | The `media-container` element |
| `playerEl` | Closest `video-player` (`PlayerHost`), resolved on mount |
| `width` | Root content width from `useResizeObserver` |
| `visible` | Mirror of the store's `controlsVisible` |
| `started` | Mirror of `selectPlayback(...).started` |
| `menuOpen` | Settings menu open, reported by `SkinControlBar` |
| `subtitleDialogOpen` | Subtitle style dialog open (`v-model:open`) |
| `isFullscreen` | `document.fullscreenElement === rootRef` |
| `fullscreenSupported` | `document.fullscreenEnabled` or `webkitFullscreenEnabled` |
| `coarsePointer` | `useMediaQuery('(pointer: coarse)')` |
| `snapHidden` | One-frame flag that disables transitions while hiding controls |
| `releaseLock` | Undo function of the store's controls lock |

Breakpoints: `lt200`, `lt240`, `lt280`, `lt360`, `lt384`, `lt480`, `lt512` — all computed
from `width`.

### Functions

| Function | Behaviour | Side effects |
| --- | --- | --- |
| `controlsState()` | `selectControls(store.state)`, `null` on error or no store | none |
| `hideControls()` | `snapHidden = true`, `toggleControls(false)`, clears the flag on the next animation frame | store + one `requestAnimationFrame` |
| `show()` | `toggleControls(true)` | store |
| `toggleControlsTap()` | Hides when `visible`, else shows | store |
| `syncLock()` | Acquires one controls lock while the menu or the subtitle dialog is open, releases it when both close | store |
| `refreshStarted()` | Reads `selectPlayback(...).started` | none |
| `refreshControls()` | Reads `controlsVisible` (default true) | none |
| `onFullscreenChange()` | Recomputes `isFullscreen` | none |
| `openSubtitleDialog()` | Closes the menu and opens the dialog | refs |
| `toggleFullscreen()` | Enters/exits fullscreen on the root; closes the menu first on entry | `document.requestFullscreen` / `exitFullscreen` |

`hideControls` exists because pausing must show only the notification: the controls and
the centre button are hidden in the same frame as the pause, with transitions disabled for
that frame. While paused the library keeps the controls visible, so the function only has
a visible effect while playing.

### Wiring

| Source | Handler |
| --- | --- |
| `useResizeObserver(rootRef)` | `width` |
| `useEventListener(rootRef, 'skin:open-subtitle-style')` | `openSubtitleDialog` — the settings menu dispatches this bubbling `CustomEvent` on `.video-skin-root` |
| `useEventListener(document, 'fullscreenchange')` | `onFullscreenChange` |
| `watch([menuOpen, subtitleDialogOpen])` | `syncLock` |
| `onMounted` | Resolve `playerEl`, subscribe to the store (`refreshStarted` + `refreshControls`), initial `width`, `show()`, fullscreen support probe |
| `onBeforeUnmount` | Release the lock, unsubscribe |

### Template

```html
<media-container ref="rootRef" class="video-skin-root video-skin"
                 :class="visible ? '' : 'cursor-none'"
                 data-theme="default" data-preset="video">
  <slot />                                   <!-- the media element -->
  <div data-click-layer class="absolute inset-0 " />
  <skin-overlays />
  <section class="video-controls" aria-label="Media player"
           :class="snapHidden ? '[&_*]:transition-none!' : ''">
    <skin-center-controls :visible :menu-open :coarse :compact="lt360" />
    <skin-control-bar ... @toggle-fullscreen @menu-open @poke="show" />
  </section>
  <skin-subtitles :visible />
  <skin-subtitle-style-dialog v-model:open="subtitleDialogOpen" />
  <skin-feedback @poke="show" @hide-controls="hideControls"
                 @toggle-controls="toggleControlsTap"
                 @toggle-fullscreen="toggleFullscreen" />
</media-container>
```

The transparent `data-click-layer` is the only element that toggles playback on a mouse
click; the gesture code checks for that attribute. Subtitles are rendered after the
controls section so the control-bar scrim does not paint over the cues.

`rootRef` is `media-container`, and `SkinSubtitleStyleDialog` portals into the fullscreen
element, so the dialog stays visible in fullscreen.

## `SkinFeedback.vue`

Thin composition root for input and announcements.

| Item | Detail |
| --- | --- |
| Emits | `poke`, `toggle-controls`, `hide-controls`, `toggle-fullscreen` (`SkinFeedbackEmits`) |
| Composables | `usePlaybackRights` (`canControl`), `useSkinFeedback`, `useSkinShortcuts`, `useSkinGestures` |
| Store | `findPlayerStore(rootRef)` on mount |
| Children | `SkinIndicator` |

`surface()` returns `rootRef.parentElement` (the skin root) because the feedback root is
`display: contents` and a sibling of the video; pointer geometry must come from the element
that contains both the video and the controls.

Listeners, all attached through `useEventListener` and removed on unmount:

| Target | Event | Handler |
| --- | --- | --- |
| `window` | `keydown` | `shortcuts.onKeyDown` |
| `surface` | `pointerdown` | `gestures.onPointerDown` |
| `surface` | `pointerup` | `gestures.onPointerUp` |

Rendered: a `.sr-only` `role="status"` `aria-live="polite"` `aria-atomic="true"` div with
`announceMessage`, and `<skin-indicator :indicator="indicator" />`.

## Input handling

```mermaid
flowchart TD
    K["keydown on window"] --> KE{"editable target, or ctrl/meta/alt?"}
    KE -->|yes| KX["ignored"]
    KE -->|no| KM{"key"}
    KM -->|"Space or k"| P1["toggle pause"]
    KM -->|"m"| P2["toggle mute"]
    KM -->|"ArrowRight, l"| P3["seek +10 s"]
    KM -->|"ArrowLeft, j"| P4["seek -10 s"]
    KM -->|"ArrowUp / ArrowDown"| P5["volume plus/minus 0.05"]
    KM -->|"0-9"| P6["seek to N x 10 percent"]
    KM -->|"Home / End"| P7["seek to 0 / 100 percent"]
    KM -->|"greater-than / less-than"| P8["next / previous speed"]
    KM -->|"f"| P9["emit toggle-fullscreen"]
    KM -->|"c"| P10["toggle subtitles and report the pick"]
    KM -->|"i"| P11["toggle picture in picture"]
    KM -->|other| KX
    P1 --> DONE["preventDefault, stopPropagation, emit poke"]
    P2 --> DONE
    P3 --> DONE
    P4 --> DONE
    P5 --> DONE
    P6 --> DONE
    P7 --> DONE
    P8 --> DONE
    P9 --> DONE
    P10 --> DONE
    P11 --> DONE
```

```mermaid
flowchart TD
    A["pointerdown on skin root"] --> B["record time, clientX/Y, pointerType"]
    B --> C["pointerup"]
    C --> D{"primary button?"}
    D -->|no| Z["ignored"]
    D -->|yes| E{"held longer than 250 ms or moved more than 12 px?"}
    E -->|yes| Z
    E -->|no| F["compute region: left, centre, right by thirds"]
    F --> G{"pointerType mouse?"}
    G -->|yes| H{"target has data-click-layer?"}
    H -->|no| Z
    H -->|yes| I{"second click within 350 ms and 40 px?"}
    I -->|yes| J["toggle fullscreen, cancel pending click"]
    I -->|no| K["after 350 ms: toggle playback"]
    G -->|no| L{"second tap within 350 ms and 40 px?"}
    L -->|yes| M{"region"}
    M -->|left| N["seek -10 s"]
    M -->|right| O["seek +10 s"]
    M -->|centre| P["toggle fullscreen"]
    L -->|no| Q["emit toggle-controls"]
```

## `useSkinShortcuts.ts`

```ts
export interface SkinShortcutOptions {
    store: () => VideoPlayerStore | null;
    canControl: ComputedRef<boolean>;
    announce: (message: string) => void;
    flash: (next: SkinIndicatorState) => void;
    volumeLevel: (volume: number, muted: boolean) => 'off' | 'low' | 'high';
    emit: SkinFeedbackEmits;
}
```

Returns `{ doTogglePaused, doSeekStep, doToggleFullscreen, onKeyDown }`.

| Function | Behaviour | `canControl` gate | Side effects |
| --- | --- | --- | --- |
| `doTogglePaused()` | Decides `willPlay` from `playback.paused`/`autoplaying`/`ended`, calls `togglePausedAction`, announces and flashes | yes | `announce`, `flash`, `emit('hide-controls')` when pausing |
| `doToggleMuted()` | `willMute = !(muted \|\| volume === 0)`, `toggleMutedAction`, announces `Muted` or `Volume N` | no | `announce`, `flash` (kind `volume`) |
| `doSeekStep(seconds)` | `seekByAction(store, seconds)`; announces the target time (computed before the seek settles) | yes | `announce`, `flash` (kind `seek`, icon `chevron`) |
| `doVolumeStep(delta)` | `setVolumeAction` with the clamped sum | no | `announce`, `flash` (kind `volume`) |
| `doSpeedStep(up)` | Picks the next/previous entry of the sorted `playbackRates`; no-op at the ends | yes | `setPlaybackRateAction`, `announce`, `flash` (kind `status`) |
| `doSeekPercent(percent)` | `seekToAction(percent/100 * duration)` when the duration is known | yes | `announce` only (no flash) |
| `doToggleFullscreen()` | `emit('toggle-fullscreen')` | no | emit |
| `doTogglePip()` | `selectPiP`, `requestPictureInPicture`/`exitPictureInPicture`, announces | no | PiP API call, `announce` |
| `isEditable(target)` | True for `INPUT`, `TEXTAREA`, `SELECT`, `contentEditable`, or a target inside `[role="dialog"]`, `[role="slider"]`, `[role="radiogroup"]` | – | none |
| `onKeyDown(event)` | Key map above; `c` also calls `requestCaptionPick({kind:'on'\|'off'})` from the pre-toggle state | per action | `preventDefault`, `stopPropagation`, `emit('poke')` |

All store reads/writes are inside `try/catch` with no action on failure (engine
mid-rebuild).

## `useSkinGestures.ts`

```ts
export interface SkinGestureOptions {
    surface: () => HTMLElement | null;
    togglePaused: () => void;
    seekStep: (seconds: number) => void;
    toggleFullscreen: () => void;
    emit: SkinFeedbackEmits;
}
```

`DOUBLE_CLICK_MS = 350`. Returns `{ onPointerDown, onPointerUp }`.

State: `pendingClick` (the debounce timeout), `lastTapAt`, `lastTapX`, `downAt`, `downX`,
`downY`, `downPointerType`.

`regionOf(clientX, rect)` splits the surface into thirds: `< 1/3` left, `> 2/3` right,
otherwise centre.

`onPointerUp` behavior:

1. `event.button !== 0` → ignore (right and middle clicks do nothing).
2. Held longer than 250 ms or moved more than 12 px → ignore (drags on the slider and
   control-bar clicks do not toggle).
3. Mouse: only an element carrying `data-click-layer` acts. A single click is deferred by
   350 ms; a double click within the window cancels the pending toggle and enters
   fullscreen instead.
4. Touch/pen: a double tap seeks by region or enters fullscreen; a single tap emits
   `toggle-controls`.

`onBeforeUnmount` clears the pending click timer.

Fullscreen itself is owned by `VideoSkin.toggleFullscreen`, so the keyboard `f`, the top
control button, the mouse double click and the touch centre double tap all end in the same
function.

## `useSkinFeedback.ts` and `SkinIndicator.vue`

`useSkinFeedback()` returns `{ announceMessage, indicator, announce, flash, volumeLevel }`.

| Function | Behaviour | Timers |
| --- | --- | --- |
| `announce(message)` | Clears the message, then sets it after 30 ms (forces screen readers to re-read identical text) | `setTimeout` 30 ms, previous timer cleared |
| `flash(next)` | Sets `indicator = { ...next, key: Date.now() }` and clears it after 1000 ms; the `key` restarts the transition | `setTimeout` 1000 ms, previous cleared |
| `volumeLevel(volume, muted)` | `'off'` when muted or zero, `'low'` below 0.5, else `'high'` | none |

Both timers are cleared in `onBeforeUnmount`.

`SkinIndicator.vue`:

```ts
export interface SkinIndicatorState {
    kind: 'volume' | 'status' | 'seek' | 'playback';
    icon: string;   // SkinIcon name
    label: string;
    value: string;  // rendered instead of label when non-empty
    key: number;    // transition restart key
}
```

Props: `indicator: SkinIndicatorState | null`. Three render branches — `playback` (big
circle with the icon), `seek` (chevron + seconds), and the `status`/`volume` pill at the
top. The fade/scale transition is applied to the shapes, not to the wrapper, because an
ancestor with `opacity < 1` would cancel their backdrop blur. The layer is
`pointer-events-none`, `aria-hidden`.

## Related

- Store action wrappers and `findPlayerStore` live in `skin/usePlayerSkin.ts`
  (see `skin-controls.md`).
- Playback rights (`canControl`) come from `web/app/player/playback-rights.ts`
  (see `player-runtime.md`).
