// Keeps a settings popup centred on its anchor inside the player, and keeps the heads of its
// menus inset by the scrollbar of the active list. The popup's own size animation is left to
// motion-v (layout animation on the popup element, see SkinSettingsMenu).

import { useMutationObserver, useResizeObserver } from '@vueuse/core';
import type { Ref } from 'vue';
import { fitInsidePlayer } from './fitInsidePlayer';

export function usePopupSize(popupRef: Readonly<Ref<HTMLElement | null>>): void {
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

    function refresh(): void {
        syncScrollbarInset();
        const pop = popupRef.value;
        if (pop) {
            fitInsidePlayer(pop, true);
        }
    }

    // The popup's size changes when its content changes and while it animates, so its
    // own box is watched too; both re-run the inset and the centring.
    useResizeObserver(popupRef, refresh);
    useMutationObserver(popupRef, refresh, {
        childList: true,
        subtree: true,
        characterData: true,
    });
}
