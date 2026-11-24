// Mobile side-panel behaviour for the room sidebar: swipe to open and close,
// focus hand-off on open and close, and the flag that puts the shifted stage
// out of reach. Below the desktop breakpoint the sidebar is a panel that
// slides in from the right and pushes the video left; the CSS owns the motion.

import { useMediaQuery, useSwipe } from '@vueuse/core';
import { computed, nextTick, type Ref, watch } from 'vue';

// Same breakpoint as the desktop column (Tailwind lg) and the sidebar default.
export const WIDE_LAYOUT_QUERY = '(min-width: 1024px)';

// Minimum horizontal travel, in px, that counts as a swipe.
export const SWIPE_THRESHOLD_PX = 60;

export interface RoomSidePanelOptions {
    layoutEl: Ref<HTMLElement | null>;
    panelEl: Ref<HTMLElement | null>;
    // true while the sidebar is hidden.
    collapsed: Ref<boolean>;
    // Returns focus to the header toggle that opened or closed the panel.
    focusToggle: () => void;
    // true in the bottom-sheet layout: the sidebar sits under the video, so
    // nothing covers the stage and the swipe gestures belong to the sheet.
    sheetMode: Ref<boolean>;
}

export function useRoomSidePanel(options: RoomSidePanelOptions) {
    const isWide = useMediaQuery(WIDE_LAYOUT_QUERY);
    // The panel covers the stage on narrow screens while it is open.
    const mobilePanelOpen = computed(
        () => !isWide.value && !options.sheetMode.value && !options.collapsed.value,
    );

    watch(
        () => options.collapsed.value,
        (collapsed) => {
            if (isWide.value) {
                return;
            }
            if (collapsed) {
                options.focusToggle();
                return;
            }
            focusPanelOnOpen();
        },
    );

    // The panel loses `inert` in the same flush; focus after it renders.
    // preventScroll: the layout clips with overflow hidden and a scroll
    // there would shift the track.
    async function focusPanelOnOpen(): Promise<void> {
        await nextTick();
        options.panelEl.value?.focus({ preventScroll: true });
    }

    useSwipe(options.layoutEl, {
        threshold: SWIPE_THRESHOLD_PX,
        passive: true,
        onSwipeEnd: (_event, direction) => {
            if (isWide.value || options.sheetMode.value) {
                return;
            }
            if (direction === 'left' && options.collapsed.value) {
                options.collapsed.value = false;
            } else if (direction === 'right' && !options.collapsed.value) {
                options.collapsed.value = true;
            }
        },
    });

    return { isWide, mobilePanelOpen };
}
