# Skin shared pieces

Files: `web/src/components/player/skin/SkinIcon.ts` (74 lines),
`web/src/components/player/skin/SkinTooltip.vue` (46),
`web/src/components/player/skin/fitInsidePlayer.ts` (30),
`web/src/components/player/skin/usePopupSize.ts` (36).

## `SkinIcon.ts`

A functional component mapping the skin's icon names to Lucide components
(`@lucide/vue`), so callers keep using string names.

```ts
export default defineComponent({
    name: 'SkinIcon',
    props: { name: { type: String, required: true } },
    setup(props) { /* render */ },
});
```

Props: `name` (required `string`). No emits, no slots.

Render: `<span class="skin-icon block max-w-full" aria-hidden="true">` containing the
resolved icon with `class="block h-full w-full"`, or no child at all for an unknown name.
Size therefore comes from the caller's classes (`size-4.5`, `size-6.75`, …).

The 25 names:

| Name | Lucide icon | Used by |
| --- | --- | --- |
| `airplay-enter`, `airplay-exit` | `Airplay` | not referenced by any current component |
| `captions-off`, `captions-on` | `CaptionsOff`, `Captions` | captions button, settings row |
| `cast-enter`, `cast-exit` | `Cast` | top controls |
| `check` | `Check` | radio list, track menu |
| `chevron` | `ChevronRight` | submenu back (rotated by class), seek indicator, preview rows |
| `fullscreen-enter`, `fullscreen-exit` | `Maximize`, `Minimize` | top controls |
| `gear` | `Settings` | settings trigger |
| `pause`, `play`, `restart` | `Pause`, `Play`, `RotateCcw` | play button |
| `pip-enter`, `pip-exit` | `PictureInPicture2`, `PictureInPicture` | top controls |
| `seek` | `RotateCw` | centre seek buttons (mirrored with `-scale-x-100` for backward) |
| `speech` | `Languages` | audio settings row |
| `speed` | `Gauge` | speed row and status indicator |
| `spinner` | `LoaderCircle` | buffering overlay |
| `switches` | `SlidersHorizontal` | quality row |
| `type` | `Type` | subtitle style row |
| `volume-high`, `volume-low`, `volume-off` | `Volume2`, `Volume1`, `VolumeX` | volume control, indicators |

`airplay-enter`/`airplay-exit` are registered but no component renders them; AirPlay is
only probed (and unused) in `SkinTopControls.vue`.

## `SkinTooltip.vue`

| Item | Detail |
| --- | --- |
| Props | `label` (required `string`), `shortcut` (`string`, default `''`) |
| Emits | none |
| Children | none |

The tooltip is positioned above the wrapping control by CSS and kept inside the player by
`fitInsidePlayer`:

```ts
function fit(): void {
    if (rootRef.value) fitInsidePlayer(rootRef.value, true);
}
useEventListener(() => rootRef.value?.parentElement ?? null, ['pointerenter', 'focusin'], fit);
```

Side effects: reads layout of the tooltip, the anchor (`offsetParent`) and `.video-skin`,
and writes `el.style.transform`. The 600 ms hover delay and the fade/scale/blur transition
are CSS (`group-hover:delay-[600ms]`, `group-focus-visible:*`); the component itself has no
timer. `role="tooltip"`; the shortcut renders as a `kbd`-styled span when non-empty.

## `fitInsidePlayer.ts`

```ts
export const BOUNDARY_PAD = 12;
export function fitInsidePlayer(el: HTMLElement, centred: boolean): void
```

Keeps a floating element inside the player container.

Algorithm:

1. `bounds = el.closest('.video-skin')`, `anchor = el.offsetParent`. If either is missing,
   return without touching the element.
2. `width = el.offsetWidth`, `c` = bounds rect, `a` = anchor rect.
3. `layoutLeft = a.left + el.offsetLeft` — the element's **untransformed** left edge;
   `base = centred ? -width / 2 : 0` (a centred element is translated by half its width).
4. `left = layoutLeft + base`. If `left < c.left + 12`, `dx` shifts right; else if
   `left + width > c.right - 12`, `dx` shifts left.
5. Write `el.style.transform = tx === 0 ? '' : 'translateX(<tx>px)'` with
   `tx = base + dx`.

Using `offsetLeft`/`offsetWidth` rather than `getBoundingClientRect()` means an element in
the middle of its scale/fade transition is placed where it will end up, not where it
currently appears. The 12 px margin matches the packaged positioner's boundary offset.

The `transform` write means callers must not use `transform` for anything else on the same
element (the CSS uses `left`/`bottom` placement).

## `usePopupSize.ts`

```ts
export function usePopupSize(
    popupRef: Ref<HTMLElement | null>,
    contentRef: Ref<HTMLElement | null>,
)
```

Sizes a popup to its active panel, with a transition between the old and new size, then
re-centres it.

`fitPopup()`:

1. Read `before = { width: pop.offsetWidth, height: pop.offsetHeight }`.
2. Set `width`/`height` to `auto`, measure `next`.
3. If `before.width > 0`: write `before` back and force a reflow (`void pop.offsetHeight`)
   — this is what makes the CSS width/height transition run from the old size.
4. Write `next` in px.
5. `fitInsidePlayer(pop, true)`.

`useResizeObserver(contentRef, () => fitPopup())` re-runs whenever the observed panel
changes and stops on unmount. Side effects are inline `style.width`/`style.height` writes
plus the transform write inside `fitInsidePlayer`.

Used by `SkinSettingsMenu.vue` with the popover element and its scrolling content div, so
switching between the root panel and a submenu animates the popover between the two
panels' sizes.
