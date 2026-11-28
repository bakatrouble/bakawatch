// Sizes a settings popup to its panel and keeps it centred on its anchor inside the player.
// The popup's width and height animate (CSS transition on both) from the size on screen to
// the panel's natural size, so a change of panel grows or shrinks the popup smoothly.

import { useMutationObserver, useResizeObserver } from '@vueuse/core';
import type { Ref } from 'vue';
import { fitInsidePlayer } from './fitInsidePlayer';

export function usePopupSize(
    popupRef: Ref<HTMLElement | null>,
    contentRef: Ref<HTMLElement | null>,
): void {
    function fitPopup(): void {
        const pop = popupRef.value;
        if (!pop) {
            return;
        }
        // Layout sizes (not transformed rects): the scale of the enter animation is ignored,
        // and a size mid-transition is the start of the next animation.
        const from = { width: pop.offsetWidth, height: pop.offsetHeight };
        // The natural size: the panel laid out with auto width and height (the popup's
        // max-height still caps it).
        pop.style.width = 'auto';
        pop.style.height = 'auto';
        const to = { width: pop.offsetWidth, height: pop.offsetHeight };
        pop.style.width = `${from.width}px`;
        pop.style.height = `${from.height}px`;
        void pop.offsetHeight;
        pop.style.width = `${to.width}px`;
        pop.style.height = `${to.height}px`;
        fitInsidePlayer(pop, true);
    }

    // Size changes arrive from the panel's own box (resize) and from its content (rows
    // added, removed or relabelled, a track list filling in), so both are watched. The
    // resize callback defers to the next frame: fitting resizes the panel inside the
    // observer's own cycle otherwise ("ResizeObserver loop" errors).
    useResizeObserver(contentRef, () => requestAnimationFrame(fitPopup));
    useMutationObserver(contentRef, () => fitPopup(), {
        childList: true,
        subtree: true,
        characterData: true,
    });
}
