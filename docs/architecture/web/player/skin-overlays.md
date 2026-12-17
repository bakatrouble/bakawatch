# Skin overlays and subtitles

Files: `web/app/components/player/skin/SkinOverlays.vue` (171 lines),
`web/app/components/player/skin/SkinSubtitles.vue` (226),
`web/app/components/player/skin/SkinSubtitleStyleDialog.vue` (243).

## `SkinOverlays.vue`

Poster, buffering spinner, error dialog and title. All four read the store; there are no
props, emits or children (apart from `SkinIcon` for the spinner).

| Store read | Field | Rendered as |
| --- | --- | --- |
| `selectPlayback` | `waiting` | Spinner layer (`role="status" aria-label="Loading"`) |
| `selectPlayback` | `started` | Refreshed, but **not rendered** |
| `selectMetadata` | `poster` | `<img>` over the picture when non-empty |
| `selectMetadata` | `title` | Top-left truncated text when non-empty |
| `selectError` | `error` | Error dialog |

Error text resolution in `refresh()`:

1. Object error → title is `"Something went wrong."`; message is `ERROR_TITLES[code]` when
   `code` is a known string, else the error's own `message`, else
   `"An unexpected error occurred."`.
2. String error → the string as the message.
3. Otherwise both are cleared and no dialog renders.

`ERROR_TITLES` covers `aborted`, `network`, `decode`, `source`, `encrypted`, `unplayable`
with one sentence each.

`dismissError()` calls `selectError(store.state)?.dismissError()` — the engine keeps a media
error until dismissed, and a recovered load does not emit `emptied`, so the dialog would
otherwise outlive the recovery. `useRoomPlayerMediaEvents.clearRecoveredError()` calls
`dismissPlayerError(media)` for the same reason without a click.

Layout: poster `pointer-events-none absolute inset-0`; spinner layer
`pointer-events-none absolute inset-0 grid place-items-center`; error layer
`absolute inset-0 grid place-items-center p-6` with a scrim and a dialog
(`role="alertdialog" aria-modal="true"`) holding an OK button; title
`pointer-events-none absolute top-2 left-4 max-w-[60%] truncate`.

## `SkinSubtitles.vue`

The Vue-rendered cue overlay. Native cue drawing is hidden globally, and this component
re-draws the active cues so karaoke timing tags can dim words that are not reached yet.

| Item | Detail |
| --- | --- |
| Props | `visible` (`boolean`, default `true`) — false while the controls are auto-hidden |
| Emits | none |
| Children | none |
| Inputs | `subtitleStyle` (shared ref from `web/app/player/subtitle-style.ts`), `timedPieces`/`karaokeLines` from `web/app/player/vtt-words.ts` |

### State

| Name | Meaning |
| --- | --- |
| `lines` | `KaraokeWord[][]` currently drawn |
| `lastKey` | JSON of the last drawn lines, to skip redundant renders |
| `media` | The found media element (`video` or `hlsjs-video`), cached |
| `boundTracks` | Tracks with a `cuechange` listener attached |
| `observer` | `MutationObserver` on the `video-player` host |
| `cueSheet` (module-level `let`) | One constructed `CSSStyleSheet` shared by all shadow roots |

### Functions

| Function | Behaviour |
| --- | --- |
| `cueFallback(cue)` | Text from `getCueAsHTML()` when available (no VTT payload), else `''` |
| `cueLines(cue, now)` | Uses `VTTCue.text` when it is a string (`timedPieces(payload, cue.startTime)`), else the fallback as one piece; returns `karaokeLines(source, now)` |
| `refresh()` | Walks `media.textTracks`, keeps `captions`/`subtitles` tracks with `mode === 'showing'`, collects `activeCues`, re-renders only when the JSON key changed |
| `unbind()` | Removes `cuechange` from every bound track, `timeupdate` and `loadedmetadata` from the media, `change`/`addtrack`/`removetrack` from the track list |
| `rebind()` | Unbinds, then binds `cuechange` on each caption/subtitle track, `timeupdate` and `loadedmetadata` on the media, `change`/`addtrack`/`removetrack` on `media.textTracks`, re-finds the second track, and refreshes. `loadedmetadata` and `addtrack` cover a new item on the same element: a `<track>` added to it fires no `change` |
| `hideShadowCues(el)` | Adds `CUE_RULE` to `el.shadowRoot.adoptedStyleSheets` (created once) |
| `findMedia()` | Resolves `closest('video-player')` → `querySelector('video, hlsjs-video')`; hides shadow cues; rebinds when the element changed |

`CUE_RULE` is `video::cue { visibility: hidden; opacity: 0; color: transparent;
background: transparent; text-shadow: none; outline: none; }`. Document styles do not reach
an open shadow root, and `<hlsjs-video>` draws cues inside one, so the same rule is adopted
into that root; `style.css` covers the plain `<video>` case.

Lifecycle: `onMounted` → `findMedia()` and a `MutationObserver` with
`{ childList: true, subtree: true }` on the `video-player` host, because the engine swaps
`video`/`hlsjs-video` on source changes. `onBeforeUnmount` → disconnect, unbind, clear
`media`.

### Template

```html
<div class="skin-subtitles-layer" :class="visible ? 'bottom-[4.75rem]' : 'bottom-4'" aria-hidden="true">
  <div v-if="lines.length > 0" class="skin-subtitles-box" :style="overlayStyle">
    <p v-for="(line, at) in lines" :key="at" class="skin-subtitles-line">
      <span v-for="(word, wordAt) in line" :key="wordAt"
            :class="word.future ? 'opacity-40' : ''">{{ word.text }}</span>
    </p>
  </div>
</div>
```

`overlayStyle` is `subtitleOverlayStyle(subtitleStyle.value)`: font stack, size
(`calc(1.125rem * sizePercent/100)`), background `rgba(...)` from the hex colour and the
opacity, text colour and alignment. The layer is `pointer-events-none`; the box is styled
by `style.css` classes (`skin-subtitles-box`, `skin-subtitles-line`).

Track selection does not happen here: it flows through the store
(`selectTextTrack`/`toggleSubtitles`) and, for YouTube, through the adapter's
`textTracks` list. This component only mirrors what is showing.

### Second subtitle track

`second-caption.ts` holds the viewer's second track as an engine label (session-level, not stored
with the item; unique per item, see `engineLabels`). Settings → "Second subtitles" lists the captions except the primary one (`SkinTrackMenu`
with `secondary`). A WebVTT second track is set to `mode = 'hidden'` by `SkinSubtitles`
(`applySecondary()`): the browser draws nothing for it, its cues are read from `activeCues` and
drawn in a box at the top of the player viewport when the style's `secondaryPosition` is `top` (its own layer), or in the bottom stack under the primary box when it is `bottom` (dialog's Second track toggle). A styled (ASS/SSA) second track gets its own `AssSubtitles`
engine (`track` prop) on the same video, so it is positioned by its own styles.

### Furigana (Furifont)

The style dialog's Furigana toggle (Off, Hiragana, Romaji) sets `subtitleStyle.furigana`. When
it is on, the overlay uses Furifont Sans (the VF face of the `furifont` release, fetched from
furifont.antfu.me on first use, `furigana.ts`), and `@furifont/helper-web`'s okurigana reader
splits each word into plain and `salt` pieces, so okurigana readings always show. The font
choice applies with furigana off. Karaoke words are read one by one, so a kanji run split across
two timed words can lose its okurigana reading.

## `SkinSubtitleStyleDialog.vue`

Dialog that edits the shared subtitle style live; the style is persisted to
`localStorage` by `web/app/player/subtitle-style.ts`.

| Item | Detail |
| --- | --- |
| Model | `defineModel<boolean>('open', { required: true })` |
| Props | none beyond the model |
| Emits | none |
| Children | `Dialog` with `DialogHeader`, `DialogTitle`, `DialogDescription`, `DialogFooter`, `DialogClose`, `DialogOverlay` (shadcn-vue); reka-ui `DialogPortal` and `DialogContent` used directly; `Button`, `Slider`, `Popover`, `ColorPicker` (shadcn-vue, from `@/components/ui/...`); reka-ui `PopoverContent`, `PopoverPortal` |
| Shared state | `subtitleStyle`, `subtitleOverlayStyle`, `resetSubtitleStyle` |

### Fullscreen portal

```ts
const inFullscreen = ref(false);
const portalTo = computed<string | undefined>(() =>
    inFullscreen.value ? ':fullscreen' : undefined,
);
```

`syncFullscreen()` runs on mount and on every `fullscreenchange` (via `useEventListener`).
The dialog renders reka-ui's `DialogPortal` with `:to="portalTo"`: by default (`undefined`)
it portals to `body`; while the player is fullscreen it portals into the fullscreen element,
the only subtree that is displayed. The color-picker popovers use `popover-portal` with the
same `:to` value.

### Bindings

| Binding | Type | Notes |
| --- | --- | --- |
| `sizeValue` | computed get `[sizePercent]`, set array-or-number → `sizePercent` | The slider reads an array but emits a plain number with one thumb |
| `opacityValue` | computed get `[backgroundOpacity]`, set → `backgroundOpacity` | Same array/number handling |
| `font` | computed get/set `SubtitleFont` | `FONTS = sans \| serif \| mono` |
| `align` | computed get/set `SubtitleAlign` | `ALIGNS = left \| center \| right` |
| `previewStyle` | computed | `subtitleOverlayStyle(subtitleStyle.value)` for the sample box |

Every write updates `subtitleStyle`, whose deep `watch` in `subtitle-style.ts` saves to
`localStorage` immediately. There is no OK/Apply step: the dialog description says changes
apply at once and are saved on the device.

### Template

- Preview box with two sample lines using `previewStyle`.
- Font: `fieldset` of three `Button`s with `aria-pressed`, active state styled with
  `bg-primary/30`.
- Size: `Slider` 50–200 step 10, label `"Size · N%"`.
- Text colour and Background: reka-ui `PopoverContent` in a `Popover` (content side `top`)
  each holding a `ColorPicker` bound with `v-model` directly to `subtitleStyle.color` /
  `subtitleStyle.background`; the trigger shows a colour swatch and the hex value.
- Opacity: `Slider` 0–100 step 1.
- Alignment: three `Button`s with `aria-pressed`.
- Footer: `Reset` → `resetSubtitleStyle()` (restores defaults, which the watch then saves),
  `Done` → `open = false`.

`Reset` and `Done` are the only buttons that change state other than the bindings; the
modal's own close (overlay click / Escape) sets the model through `v-model:open`.
