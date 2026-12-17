# Skin menus

Files: `web/app/components/player/skin/SkinSettingsMenu.vue` (400 lines),
`web/app/components/player/skin/useSettingsState.ts` (133),
`web/app/components/player/skin/SkinTrackMenu.vue` (354),
`web/app/components/player/skin/SkinRadioList.vue` (36).

The settings menu is the only place the skin writes quality, audio and caption choices.
Each write goes through the store, so the YouTube adapter and the Video.js engine both see
it, and items that the views must record (audio, captions) are also reported through the
module-level hand-offs in `web/app/player/`.

## `SkinSettingsMenu.vue`

### Props and emits

| Prop | Type | Default | Use |
| --- | --- | --- | --- |
| `compact` | `boolean` | `false` | Applies the compact popover layout (`settingsMenuLayoutClasses`); `SkinControlBar` passes it below 360 px and below 240 px |

`emit('open-change', open: boolean)` — consumed by `SkinControlBar`, which forwards it to
`VideoSkin` as `menu-open`, which uses it to hold a controls lock while the menu is open.

### State

| Name | Meaning |
| --- | --- |
| `rootRef` | Anchor span; outside clicks are detected against it |
| `store` | `VideoPlayerStore`, attached lazily (the player element may upgrade after this skin mounts) |
| `open` | Menu open |
| `canControl` | `usePlaybackRights()` — the Speed row is hidden without it |
| `submenu` | `'' \| 'quality' \| 'audio' \| 'speed' \| 'captions'` |
| `menuRef` | Popup: sized and animated by `usePopupSize`, inset by it too |
| `useSettingsState()` | Labels and option lists (`qualityValue`, `qualityHint`, `hasQuality`, `hasAudio`, `audioHint`, `hasCaptions`, `captionsHint`, `speedValue`, `speedHint`, `qualityItems`, `speedItems`, `refresh`) |

### Functions

| Function | Behaviour | Side effects |
| --- | --- | --- |
| `toggleMenu()` | `attachStore()` then flips `open` | – |
| `closeMenu()` | `open = false` | – |
| `openSubtitleStyle()` | Closes the menu and dispatches `skin:open-subtitle-style` on `.video-skin-root` | Bubbling `CustomEvent`; `VideoSkin` listens on the container |
| `openSub(name)` | Sets `submenu` (no selection, focus stays on the clicked row) | – |
| `goBack()` | `submenu = ''` | – |
| `applyQuality(id)` | `selectQuality(store.state)?.selectVideoRendition(id)` | Store → engine → `VideoJsPlayer.syncQuality()` adopts and emits `stream-change` |
| `selectSpeed(rate)` | `setPlaybackRateAction(store, rate)` | Store → media `playbackRate` → synced rate |
| `onRootKeyDown(event)` | `Escape` closes the menu and stops propagation | – |
| `onListKeyDown(event, items)` | ArrowDown/Up move focus with wrap-around, Home/End jump to the edges, `Escape` goes back | `preventDefault`, `stopPropagation`, `.focus()` |
| `rootItems()` / `subItems()` | `[data-menu-item]` elements inside `.skin-menu-root` / `.skin-submenu` | – |
| `onDocumentPointerDown(event)` | Closes when the click is outside `rootRef` | document listener |
| `attachStore()` | Finds the store once, subscribes `refreshState(store)`, refreshes immediately | store subscription |

`watch(open)` emits `open-change`; on close it resets `submenu`; on open it focuses the
first `[data-menu-item]` after `nextTick()`.

Lifecycle: `onMounted` → `attachStore()` + `document.addEventListener('pointerdown')`;
`onBeforeUnmount` → unsubscribe + remove the listener.

### Template

```mermaid
flowchart TD
    T["gear trigger button (aria-expanded)"] --> P["popover role=menu"]
    P --> ROOT["root panel .skin-menu-root"]
    ROOT --> R1["Quality → submenu (when hasQuality)"]
    ROOT --> R2["Audio → submenu (when hasAudio)"]
    ROOT --> R3["Speed → submenu (when canControl)"]
    ROOT --> R4["Captions → submenu (when hasCaptions)"]
    ROOT --> R5["Subtitle style → opens the dialog"]
    P --> SUB["submenu panel .skin-submenu"]
    SUB --> B["Back row + divider"]
    SUB --> Q["SkinRadioList quality"]
    SUB --> S["SkinRadioList speed"]
    SUB --> A["SkinTrackMenu kind=audio"]
    SUB --> C["SkinTrackMenu kind=captions"]
```

Rows show a hint on the right (`qualityHint`, `audioHint`, `speedHint`, `captionsHint`)
before the chevron. The two panels are swapped by a 250 ms transition of opacity and
translate: forward (into a submenu) slides the new panel in from the right and the old one out
to the left; back reverses it. The direction is `viewDirection`, set by `openSub` and `goBack`.
The leaving panel is absolutely positioned with `pointer-events-none`. Every page is laid out at the popup's content width and anchored to its right edge (`align-self: flex-end`, the leaving page `right-0`), so the slide ends at the page's final place while the popup grows. The popover is
`role="menu"` and `tabindex="-1"`, and each row is `role="menuitem"` with
`data-menu-item`.

## `useSettingsState.ts`

Reads the store into labels and lists. Returns refs plus `refresh(store)` and two computed
item arrays.

| Ref | Source | Value |
| --- | --- | --- |
| `qualityValue` | `selectQuality` | selected rendition id, else `'auto'` |
| `qualityHint` | `selectQuality` | `"<height>p"` of the selected or active rendition, else `'Auto'` |
| `qualityOptions` | `selectQuality` | `[{id:'auto', label:'Auto'}, ...renditions]` |
| `hasQuality` | `selectQuality` | rendition list non-empty |
| `hasAudio` | switchable audio list, else store `audioTrackList` | more than one entry |
| `audioHint` | same | selected/enabled label, else the first label |
| `hasCaptions` | `selectTextTrack` | any `captions`/`subtitles` track |
| `captionsHint` | same | label of the `showing` track, else `'Off'` |
| `speedValue` | `selectPlaybackRate` | current rate, default 1 |
| `speedHint` | same | `"<rate>×"` |
| `speedOptions` | `selectPlaybackRate.playbackRates` | default `[0.5, 0.75, 1, 1.25, 1.5, 2]` until the store reports its own |

`refreshAudio(store)` prefers the switchable-rendition list (`useSwitchableAudio()`) when
it is non-empty, because a single HLS master can leave the native audio list empty or
unselectable; otherwise it falls back to the native `audioTrackList`. A
`watch([published, selectedId])` re-runs `refreshAudio(lastStore)` because the published
list can change without a store update.

`qualityItems` and `speedItems` are computed `{ value, label }[]` views for
`SkinRadioList`; the speed value is stringified for the radio item protocol.

## `SkinTrackMenu.vue`

Searchable list of audio or caption tracks, used inside the settings submenus.

### Props and state

| Item | Detail |
| --- | --- |
| Props | `kind: 'audio' \| 'captions'` (required) |
| Emits | none |
| Store reads | `selectAudioTrack`, `selectTextTrack` |
| Shared state | `useSwitchableAudio()`, `useAutoDubbedAudioLabels()`, `useUnavailableCaptions()`, `chooseSwitchableAudio`, `requestCaptionPick` |
| Pure helpers | `splitMenuEntries`, `filterTracks` |
| Constants | `OFF_ID = 'off'`, `UNAVAILABLE_NOTE = 'image subtitles not supported'` |

`MenuEntry = { id, label, language, badge, kind, disabled, note }`.

### `readEntries()`

| Case | Entries | Selected |
| --- | --- | --- |
| audio, switchable list non-empty | one per published `AudioChoice` (`language` kept, no badge/kind) | `switchable.selectedId ?? ''` |
| audio, native | store `audioTrackList` with label fallback `language ?? 'Audio'` | the `enabled` track id |
| captions | an `Off` row, then every `captions`/`subtitles` track, then one disabled row per unavailable label | the `showing` track id, else `off` |

Caption rows are named by their engine label (`engineLabels`: unique per item, so a second
track named alike reads `English #2`). A row gets a badge when two tracks share the server's
name: `CC` for `kind === 'captions'`, `SUB` otherwise. Unavailable (image) subtitles get ids `unavailable-<n>`, `disabled: true`
and the note; they are visible but never selectable. Any throw returns an empty list.

### Functions

| Function | Behaviour |
| --- | --- |
| `refresh()` | `readEntries()` into `entries`/`selectedId`; closes the auto view when it became empty |
| `openAuto()` / `goBack()` | Enter/leave the "Auto-generated" view, resetting the query |
| `select(entry)` | Disabled → ignore. Audio with switchable renditions → `chooseSwitchableAudio(id)`. Native audio → `selectAudioTrack(id)`. Captions → `selectSubtitlesTrack(null \| id)` then `requestCaptionPick({kind:'off'} \| {kind:'track', label: engine label})`. Then `void refresh()` |
| `itemElements()` | `[data-menu-item]` elements under the root |
| `onSearchKeydown` | ArrowDown focuses the first item; `Escape` clears a non-empty query |
| `onListKeyDown` | ArrowUp/Down with wrap, Home/End; only when the event target itself carries `data-menu-item` |

Computed: `split` (manual/auto lists from `splitMenuEntries`), `mainFiltered`,
`autoFiltered` (`filterTracks` on label and language), `hasAuto`, `showEmpty` (only while
a query is present).

`watch([switchable.published, switchable.selectedId, unavailable.published])` re-reads the
list, because a new item or a stored audio choice changes those without a store update.

Lifecycle: `onMounted` finds the store, subscribes `refresh`, refreshes; `onBeforeUnmount`
unsubscribes.

### Template

Search input (`type="search"`, `aria-label="Search tracks"`), then either the main list
(entries plus an "Auto-generated" row when `hasAuto`) or the auto view (a "Back" row plus
the auto entries). Rows are `role="menuitemradio"` with `aria-checked`, a check icon whose
opacity follows selection, and `:disabled`/`:aria-disabled` for unavailable subtitles. Two
empty states: "No tracks match this search." and "No tracks available."

## `SkinRadioList.vue`

Stateless list for the quality and speed submenus.

| Item | Detail |
| --- | --- |
| Props | `items: { value: string; label: string }[]`, `selected: string` |
| Emits | `select(value: string)` |
| Children | `SkinIcon` (`check`) |

Each item is a `<button data-menu-item role="menuitemradio" :aria-checked>`; keyboard focus
movement is handled by the parent menu's `onListKeyDown`, which reads `data-menu-item`.
The check icon is always rendered and only its opacity changes, so rows keep their width.

Selection is applied by the parent: quality → `selectVideoRendition(id)`, speed →
`setPlaybackRateAction(store, Number(value))`.

## Where the popup geometry comes from

`usePopupSize(menuRef)` (`skin/usePopupSize.ts`) right-aligns the popover with the control bar's
content edge (`.skin-control-bar-pill`, inside its right padding), keeps it inside the player, animates its size between panels, and insets the menu heads by the list's scrollbar.
`SkinTooltip` uses `fitInsidePlayer` directly. Both are described in `skin-shared.md`.

Layout: the popover is a column (`max-h-56`) whose children are the panels. Every panel uses
the shared classes in `style.css`: `skin-menu-column`, `skin-menu-head` (fixed: the Back row,
the track search) and `skin-menu-scroll` (the only scrolling part).
