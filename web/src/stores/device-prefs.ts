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

export const SUBTITLES_ENABLED_KEY = 'bakawatch.subtitlesEnabled';
export const SUBTITLE_LANGUAGE_KEY = 'bakawatch.subtitleLanguage';

// The viewer's subtitle on/off state; null means no stored choice yet, which
// keeps the item's default track (the behaviour before the pref existed).
export type SubtitleEnabled = 'on' | 'off';

const MAX_SUBTITLE_LANGUAGE_CHARS = 64;

/** 'on'/'off'; absent or corrupt reads as no stored choice. */
export function parseSubtitleEnabled(stored: string | null): SubtitleEnabled | null {
    return stored === 'on' || stored === 'off' ? stored : null;
}

/** A trimmed BCP-47 tag or track label; absent, empty or corrupt reads as null. */
export function parseSubtitleLanguage(stored: string | null): string | null {
    if (stored === null) {
        return null;
    }
    const value = stored.trim();
    if (value === '' || value.length > MAX_SUBTITLE_LANGUAGE_CHARS) {
        return null;
    }
    return value;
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

    const storedSubtitles = useLocalStorage<SubtitleEnabled | null>(SUBTITLES_ENABLED_KEY, null, {
        serializer: {
            read: (raw) => parseSubtitleEnabled(raw),
            write: (value) => value ?? '',
        },
        writeDefaults: false,
        listenToStorageChanges: false,
        flush: 'sync',
        onError: () => undefined,
    });
    const subtitlesEnabled = computed<SubtitleEnabled | null>(() => storedSubtitles.value);

    const storedLanguage = useLocalStorage<string | null>(SUBTITLE_LANGUAGE_KEY, null, {
        serializer: {
            read: (raw) => parseSubtitleLanguage(raw),
            write: (value) => value ?? '',
        },
        writeDefaults: false,
        listenToStorageChanges: false,
        flush: 'sync',
        onError: () => undefined,
    });
    const subtitleLanguage = computed<string | null>(() => storedLanguage.value);

    function setSubtitlesEnabled(enabled: SubtitleEnabled): void {
        storedSubtitles.value = enabled;
    }

    function setSubtitleLanguage(language: string): void {
        storedLanguage.value = parseSubtitleLanguage(language);
    }

    return {
        mobileRoomLayout,
        setMobileRoomLayout,
        subtitlesEnabled,
        subtitleLanguage,
        setSubtitlesEnabled,
        setSubtitleLanguage,
    };
});
