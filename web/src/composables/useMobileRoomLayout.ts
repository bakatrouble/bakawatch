// Which room layout the narrow screen uses. The setting picks the sidebar's
// container (bottom sheet or side panel); landscape phones always use the side
// panel, and desktop (lg+) ignores the setting.

import { useMediaQuery } from '@vueuse/core';
import { computed } from 'vue';
import { type MobileRoomLayout, useDevicePrefsStore } from '../stores/device-prefs';
import { WIDE_LAYOUT_QUERY } from './useRoomSidePanel';

// Phones turned sideways: their short side is under 500px.
export const PHONE_LANDSCAPE_QUERY = '(orientation: landscape) and (max-height: 500px)';

export function useMobileRoomLayout() {
    const prefs = useDevicePrefsStore();
    const isWide = useMediaQuery(WIDE_LAYOUT_QUERY);
    const phoneLandscape = useMediaQuery(PHONE_LANDSCAPE_QUERY);
    // true: the sidebar is a bottom sheet under the video.
    const sheetMode = computed(
        () => !isWide.value && !phoneLandscape.value && prefs.mobileRoomLayout === 'sheet',
    );

    return {
        sheetMode,
        mobileRoomLayout: computed<MobileRoomLayout>(() => prefs.mobileRoomLayout),
        setMobileRoomLayout: prefs.setMobileRoomLayout,
    };
}
