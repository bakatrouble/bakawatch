// Device-local preferences (localStorage only, no server field). One store
// instance is shared by the Settings dialog and the room page, so a change
// applies in the open room without a reload.

import { useLocalStorage } from '@vueuse/core';
import { defineStore } from 'pinia';
import { type Ref, computed, customRef } from 'vue';

// Desktop room sidebar width in px (22rem by default). Clamped to a range that keeps
// the stage usable on the current window.
export const SIDEBAR_WIDTH_DEFAULT = 352;
export const SIDEBAR_WIDTH_MIN = 280;
export const SIDEBAR_WIDTH_MAX = 640;
const SIDEBAR_MIN_STAGE_PX = 360;

export function clampSidebarWidth(px: number): number {
    const windowLimit = window.innerWidth - SIDEBAR_MIN_STAGE_PX;
    const upper = Math.min(SIDEBAR_WIDTH_MAX, windowLimit);
    return Math.round(Math.min(Math.max(px, SIDEBAR_WIDTH_MIN), upper));
}

// 'sheet': the sidebar opens as a bottom sheet under the video (default).
// 'panel': the sidebar slides in from the right and pushes the video.
export type MobileRoomLayout = 'sheet' | 'panel';

// The viewer's subtitle on/off state; null means no stored choice yet, which
// keeps the item's default track (the behaviour before the pref existed).
export type SubtitleEnabled = 'on' | 'off';

// Shared pointer (`cursor:point`): the button or key that holds the pointer
// active over the video. 'right' (default) and 'middle' are mouse buttons;
// 'key' holds the `pointerKey` (a KeyboardEvent.code) instead.
export type PointerActivation = 'right' | 'middle' | 'key';

interface PrefSerializer<T> {
    read: (raw: string | null) => T;
    /** Defaults to String, which is right for numbers and strings. */
    write?: (value: T) => string;
}

// Each preference is one localStorage key. Nothing is written until the viewer
// changes it, storage errors are logged, and a write reaches storage at once.
// Every value is validated: an assignment goes through the serializer and back,
// and another tab's change (the storage event) is read through the same
// serializer, so an invalid value reads as the default a corrupt stored value does.
function devicePref<T>(key: string, fallback: T, serializer: PrefSerializer<T>): Ref<T> {
    const storage = useLocalStorage<T>(key, fallback, {
        flush: 'sync',
        onError: (error) => {
            console.error('device-prefs: localStorage access failed', error);
        },
        serializer: { read: serializer.read, write: serializer.write ?? String },
        writeDefaults: false,
    });
    const storageWrite = serializer.write ?? String;
    return customRef<T>((track, trigger) => ({
        get() {
            track();
            return storage.value;
        },
        set(value) {
            storage.value = serializer.read(storageWrite(value));
            trigger();
        },
    }));
}

function createLayoutPrefs() {
    // Any stored value other than 'panel' (absent, corrupt) reads as 'sheet'.
    const mobileRoomLayout = devicePref<MobileRoomLayout>('bakawatch.mobileRoomLayout', 'sheet', {
        read: (raw) => (raw === 'panel' ? 'panel' : 'sheet'),
    });

    // Desktop sidebar width, kept across reloads; a stored value outside the range is clamped.
    const storedSidebarWidth = devicePref<number>('bakawatch.sidebarWidth', SIDEBAR_WIDTH_DEFAULT, {
        read: (raw) => {
            const width = Number(raw);
            return raw !== null && Number.isFinite(width) ? width : SIDEBAR_WIDTH_DEFAULT;
        },
    });
    const sidebarWidth = computed<number>({
        get: () => clampSidebarWidth(storedSidebarWidth.value),
        set: (px) => {
            storedSidebarWidth.value = clampSidebarWidth(px);
        },
    });

    return { mobileRoomLayout, sidebarWidth };
}

function createPlayerPrefs() {
    // Player volume (0..1) and mute, applied to every player and kept across reloads.
    // A stored volume outside 0..1, or not a number, reads as full volume.
    const playerVolume = devicePref<number>('bakawatch.playerVolume', 1, {
        read: (raw) => {
            if (raw === null || raw.trim() === '') {
                return 1;
            }
            const volume = Number(raw);
            return Number.isFinite(volume) && volume >= 0 && volume <= 1 ? volume : 1;
        },
    });
    // Only the exact stored 'true' is muted.
    const playerMuted = devicePref<boolean>('bakawatch.playerMuted', false, {
        read: (raw) => raw === 'true',
        write: (value) => (value ? 'true' : 'false'),
    });

    // Ambient light (the glow around the stage): on by default, per device.
    // Only the stored 'off' turns it off.
    const ambientLight = devicePref<boolean>('bakawatch.ambientLight', true, {
        read: (raw) => raw !== 'off',
        write: (value) => (value ? 'on' : 'off'),
    });

    return { ambientLight, playerMuted, playerVolume };
}

// A language is trimmed and capped at 64 characters; an empty or too long one reads as null.
function languagePref(key: string) {
    return devicePref<string | null>(key, null, {
        read: (raw) => {
            const value = raw?.trim() ?? '';
            return value === '' || value.length > 64 ? null : value;
        },
        write: (value) => value ?? '',
    });
}

function createTrackPrefs() {
    // Subtitles: on/off by choice (null = no choice yet) and the preferred
    // language of the last track the viewer picked. Audio: the language of the
    // last audio rendition picked, carried to the next item that has one.
    const subtitlesEnabled = devicePref<SubtitleEnabled | null>(
        'bakawatch.subtitlesEnabled',
        null,
        {
            read: (raw) => (raw === 'on' || raw === 'off' ? raw : null),
            write: (value) => value ?? '',
        },
    );
    const subtitleLanguage = languagePref('bakawatch.subtitleLanguage');
    // The picked track's place among the tracks of its language; null when unknown.
    const subtitleIndex = devicePref<number | null>('bakawatch.subtitleIndex', null, {
        read: (raw) => {
            const value = Number(raw);
            return raw !== null && Number.isInteger(value) && value >= 0 ? value : null;
        },
        write: (value) => (value === null ? '' : String(value)),
    });
    const audioLanguage = languagePref('bakawatch.audioLanguage');

    return { audioLanguage, subtitleIndex, subtitleLanguage, subtitlesEnabled };
}

function createPointerPrefs() {
    // Shared pointer: activation, its key (used when activation is 'key'),
    // and whether this device shares a pointer at all. A key is a KeyboardEvent.code,
    // trimmed and capped at 32 characters; an empty or too long one reads as KeyP.
    const pointerActivation = devicePref<PointerActivation>(
        'bakawatch.pointerActivation',
        'right',
        {
            read: (raw) => (raw === 'middle' || raw === 'key' ? raw : 'right'),
        },
    );
    const pointerKey = devicePref<string>('bakawatch.pointerKey', 'KeyP', {
        read: (raw) => {
            const value = raw?.trim() ?? '';
            return value === '' || value.length > 32 ? 'KeyP' : value;
        },
    });
    // Only the stored 'off' turns sharing off.
    const pointerSharing = devicePref<boolean>('bakawatch.pointerSharing', true, {
        read: (raw) => raw !== 'off',
        write: (value) => (value ? 'on' : 'off'),
    });

    return { pointerActivation, pointerKey, pointerSharing };
}

export const useDevicePrefsStore = defineStore('devicePrefs', () => {
    const { mobileRoomLayout, sidebarWidth } = createLayoutPrefs();
    const { ambientLight, playerMuted, playerVolume } = createPlayerPrefs();
    const { audioLanguage, subtitleIndex, subtitleLanguage, subtitlesEnabled } = createTrackPrefs();
    const { pointerActivation, pointerKey, pointerSharing } = createPointerPrefs();

    return {
        ambientLight,
        audioLanguage,
        mobileRoomLayout,
        playerMuted,
        playerVolume,
        pointerActivation,
        pointerKey,
        pointerSharing,
        sidebarWidth,
        subtitleIndex,
        subtitleLanguage,
        subtitlesEnabled,
    };
});
