// Device-local preferences (localStorage only, no server field). One store
// instance is shared by the Settings dialog and the room page, so a change
// applies in the open room without a reload.

import { useLocalStorage } from '@vueuse/core';
import { defineStore } from 'pinia';
import { computed } from 'vue';

export const MOBILE_ROOM_LAYOUT_KEY = 'bakawatch.mobileRoomLayout';

// 'sheet': the sidebar opens as a bottom sheet under the video (default).
// 'panel': the sidebar slides in from the right and pushes the video.
export type MobileRoomLayout = 'sheet' | 'panel';

export const DEFAULT_MOBILE_ROOM_LAYOUT: MobileRoomLayout = 'sheet';

/** Any stored value other than 'panel' (absent, corrupt) reads as the default. */
export function parseMobileRoomLayout(stored: string | null): MobileRoomLayout {
    return stored === 'panel' ? 'panel' : DEFAULT_MOBILE_ROOM_LAYOUT;
}

export const useDevicePrefsStore = defineStore('devicePrefs', () => {
    const stored = useLocalStorage<MobileRoomLayout>(
        MOBILE_ROOM_LAYOUT_KEY,
        DEFAULT_MOBILE_ROOM_LAYOUT,
        {
            serializer: {
                read: (raw) => parseMobileRoomLayout(raw),
                write: (value) => value,
            },
            writeDefaults: false,
            listenToStorageChanges: false,
            flush: 'sync',
            onError: () => undefined,
        },
    );
    const mobileRoomLayout = computed<MobileRoomLayout>(() => stored.value);

    function setMobileRoomLayout(layout: MobileRoomLayout): void {
        stored.value = layout;
    }

    return { mobileRoomLayout, setMobileRoomLayout };
});
