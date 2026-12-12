// Sizes and places a settings popup. Its right edge is aligned with the right edge of the
// control bar (its content, inside the padding), so it grows to the left. Its width and height
// animate on the element itself (Web Animations, no transform), with the pages already at
// their final width. The heads of its menus are inset by the scrollbar of the active list.

import { useEventListener, useMutationObserver, useResizeObserver } from '@vueuse/core';
import { type Ref, watch } from 'vue';

import { fitInsidePlayer, layoutZoom } from './fitInsidePlayer';

const SIZE_MS = 250;
// The width every page of the popup is laid out at: the popup's content width.
const INNER_WIDTH = '--skin-menu-inner-width';

interface Size {
    width: number;
    height: number;
}

// Right-align the popup with the control bar's content edge: its `right` is the gap
// between the anchor's right edge and that edge, so the width can change freely. The gap
// is measured in visual pixels and written in layout pixels (divided by the CSS zoom).
function alignToBar(pop: HTMLElement): void {
    const bar = pop.closest<HTMLElement>('.skin-control-bar-pill');
    const anchor = pop.offsetParent as HTMLElement | null;
    if (!bar || !anchor) {
        return;
    }
    const zoom = layoutZoom(pop);
    const padRight = (parseFloat(getComputedStyle(bar).paddingRight) || 0) * zoom;
    const edge = bar.getBoundingClientRect().right - padRight;
    pop.style.left = 'auto';
    pop.style.right = `${(anchor.getBoundingClientRect().right - edge) / zoom}px`;
}

function setInnerWidth(pop: HTMLElement, size: Size): void {
    const padding =
        parseFloat(getComputedStyle(pop).paddingLeft) +
        parseFloat(getComputedStyle(pop).paddingRight);
    pop.style.setProperty(INNER_WIDTH, `${size.width - padding}px`);
}

export function usePopupSize(popupRef: Readonly<Ref<HTMLElement | null>>): void {
    // The natural size the popup last settled at, and the animation running towards it.
    let target: Size | null = null;
    let running: Animation | null = null;

    // The scrollbar of the active list takes width from it, so the heads are inset by
    // that much (see `.skin-menu-head`): head and rows then share one right edge.
    function syncScrollbarInset(): void {
        const pop = popupRef.value;
        const list = pop?.querySelector<HTMLElement>('.skin-menu-scroll');
        if (!pop || !list) {
            return;
        }
        const inset = Math.max(0, list.offsetWidth - list.clientWidth);
        pop.style.setProperty('--skin-menu-scrollbar', `${inset}px`);
    }

    // Animate from the size on screen to the natural size of the new content. A change
    // during a running animation starts from the size it has reached, so it never jumps.
    function animateTo(pop: HTMLElement, from: Size, to: Size): void {
        running = pop.animate(
            [
                { height: `${from.height}px`, width: `${from.width}px` },
                { height: `${to.height}px`, width: `${to.width}px` },
            ],
            { duration: SIZE_MS, easing: 'ease-in-out' },
        );
        running.onfinish = () => {
            running = null;
        };
    }

    function fitSize(pop: HTMLElement): void {
        // A running animation has set the size: the layout reads its current value. With
        // none running, the last settled size is the one on screen.
        const from: Size | null =
            running !== null && running.playState !== 'finished'
                ? { height: pop.offsetHeight, width: pop.offsetWidth }
                : target;
        running?.cancel();
        running = null;
        // The natural size of the new content. The pages take the width of the last
        // target while they are shown, so they are released to measure the new content.
        pop.style.setProperty(INNER_WIDTH, 'auto');
        const to: Size = { height: pop.offsetHeight, width: pop.offsetWidth };
        target = to;
        // The pages are laid out at their final width from the first frame; the popup box
        // grows over them (clipped), so rows do not reflow, wrap or change width.
        setInnerWidth(pop, to);
        if (from === null || (from.width === to.width && from.height === to.height)) {
            return;
        }
        animateTo(pop, from, to);
    }

    function refresh(): void {
        syncScrollbarInset();
        const pop = popupRef.value;
        if (pop) {
            alignToBar(pop);
            fitInsidePlayer(pop, false);
        }
    }

    // The popup is rendered only while open. Its observers attach after its first content is
    // in place, so that content is measured here: otherwise the first size change after opening
    // has no starting size and jumps.
    watch(
        popupRef,
        (pop) => {
            running?.cancel();
            running = null;
            target = null;
            if (pop) {
                fitSize(pop);
                refresh();
            }
        },
        { flush: 'post' },
    );

    // The size changes when its content changes (a view switch, a track list filling in), so
    // the content is watched. The resize observer only re-centres: a size animation resizes
    // the popup every frame, which must not trigger a new one.
    useResizeObserver(popupRef, refresh);
    useEventListener(window, 'resize', refresh);
    useMutationObserver(
        popupRef,
        () => {
            const pop = popupRef.value;
            if (pop) {
                fitSize(pop);
            }
            refresh();
        },
        { characterData: true, childList: true, subtree: true },
    );
}
