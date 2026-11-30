# Skin shared pieces

Files: `web/app/components/player/skin/SkinIcon.ts` (74 lines),
`web/app/components/player/skin/SkinTooltip.vue` (46),
`web/app/components/player/skin/fitInsidePlayer.ts` (30),
`web/app/components/player/skin/usePopupSize.ts` (36).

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
Size therefore comes from the caller's classes (`size-4.5`, `size-6.75`, ...).

The 23 names:

| Name | Lucide icon | Used by |
| --- | --- | --- |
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
export function usePopupSize(popupRef: Readonly<Ref<HTMLElement | null>>): void
```

Aligns the settings popover's right edge with the control bar's content edge (`right` in CSS,
so the width can change freely), keeps it inside the player, sizes it to its panel, and keeps the
menu heads inset by the scrollbar of the active list.

- `fitSize()` (on the popover's `MutationObserver`): the size on screen is the last settled
  size, or the size a running animation has reached. It measures the natural size of the new
  content and animates width and height from one to the other with Web Animations (250 ms,
  ease-in-out, no transform). A change during a running animation starts from the size it has
  reached, so the popover never jumps.

- `syncScrollbarInset()` sets `--skin-menu-scrollbar` on the popover: the `.skin-menu-scroll`
  list's `offsetWidth - clientWidth`. `.skin-menu-head` takes it as `margin-right`, so heads and
  rows end at the same edge with or without a scrollbar.
- `refresh()` runs the inset and `fitInsidePlayer(pop, true)`. It runs on the popover's
  `ResizeObserver` (which only re-centres: the animation resizes the popover every frame) and
  after each `fitSize()`.

`fitInsidePlayer` writes the individual `translate` property (the edge clamp). The settings popover
is not centred: it is right-aligned, and `fitInsidePlayer(pop, false)` only clamps it.
