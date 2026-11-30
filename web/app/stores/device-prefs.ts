// Device-local preferences (localStorage only, no server field). One store
// instance is shared by the Settings dialog and the room page, so a change
// applies in the open room without a reload.

import { useLocalStorage } from '@vueuse/core';
import { defineStore } from 'pinia';
import { computed } from 'vue';

const MOBILE_ROOM_LAYOUT_KEY = 'bakawatch.mobileRoomLayout';
const PLAYER_VOLUME_KEY = 'bakawatch.playerVolume';
const PLAYER_MUTED_KEY = 'bakawatch.playerMuted';
const AMBIENT_LIGHT_KEY = 'bakawatch.ambientLight';
const SUBTITLES_ENABLED_KEY = 'bakawatch.subtitlesEnabled';
const SUBTITLE_LANGUAGE_KEY = 'bakawatch.subtitleLanguage';
const POINTER_ACTIVATION_KEY = 'bakawatch.pointerActivation';
const POINTER_KEY_KEY = 'bakawatch.pointerKey';
const POINTER_SHARING_KEY = 'bakawatch.pointerSharing';
const SIDEBAR_WIDTH_KEY = 'bakawatch.sidebarWidth';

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

const DEFAULT_MOBILE_ROOM_LAYOUT: MobileRoomLayout = 'sheet';

/** Any stored value other than 'panel' (absent, corrupt) reads as the default. */
function parseMobileRoomLayout(stored: string | null): MobileRoomLayout {
    return stored === 'panel' ? 'panel' : DEFAULT_MOBILE_ROOM_LAYOUT;
}

const DEFAULT_PLAYER_VOLUME = 1;

/** A stored volume in 0..1; anything else (absent, corrupt, out of range) is full volume. */
function parsePlayerVolume(stored: string | null): number {
    if (stored === null || stored.trim() === '') {
        return DEFAULT_PLAYER_VOLUME;
    }
    const volume = Number(stored);
    return Number.isFinite(volume) && volume >= 0 && volume <= 1 ? volume : DEFAULT_PLAYER_VOLUME;
}

/** Only the exact stored 'true' is muted; anything else (absent, corrupt) is not muted. */
function parsePlayerMuted(stored: string | null): boolean {
    return stored === 'true';
}

const DEFAULT_AMBIENT_LIGHT = true;

/** Only the stored 'off' turns the glow off; anything else (absent, corrupt) keeps it on. */
function parseAmbientLight(stored: string | null): boolean {
    return stored !== 'off';
}

// The viewer's subtitle on/off state; null means no stored choice yet, which
// keeps the item's default track (the behaviour before the pref existed).
type SubtitleEnabled = 'on' | 'off';

const MAX_SUBTITLE_LANGUAGE_CHARS = 64;

/** 'on'/'off'; absent or corrupt reads as no stored choice. */
function parseSubtitleEnabled(stored: string | null): SubtitleEnabled | null {
    return stored === 'on' || stored === 'off' ? stored : null;
}

/** A trimmed BCP-47 tag or track label; absent, empty or corrupt reads as null. */
function parseSubtitleLanguage(stored: string | null): string | null {
    if (stored === null) {
        return null;
    }
    const value = stored.trim();
    if (value === '' || value.length > MAX_SUBTITLE_LANGUAGE_CHARS) {
        return null;
    }
    return value;
}

// Shared pointer (`cursor:point`): the button or key that holds the pointer
// active over the video. 'right' (default) and 'middle' are mouse buttons;
// 'key' holds the `pointerKey` (a KeyboardEvent.code) instead.
export type PointerActivation = 'right' | 'middle' | 'key';

const DEFAULT_POINTER_ACTIVATION: PointerActivation = 'right';
const DEFAULT_POINTER_KEY = 'KeyP';
const MAX_POINTER_KEY_CHARS = 32;

/** 'middle'/'key' read as themselves; absent or corrupt reads as the right button. */
function parsePointerActivation(stored: string | null): PointerActivation {
    return stored === 'middle' || stored === 'key' ? stored : DEFAULT_POINTER_ACTIVATION;
}

/** A KeyboardEvent.code string; absent, empty or corrupt reads as the default key. */
function parsePointerKey(stored: string | null): string {
    const value = stored?.trim() ?? '';
    return value === '' || value.length > MAX_POINTER_KEY_CHARS ? DEFAULT_POINTER_KEY : value;
}

/** Only the stored 'off' turns sharing off; anything else (absent, corrupt) keeps it on. */
function parsePointerSharing(stored: string | null): boolean {
    return stored !== 'off';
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
    const mobileRoomLayout = computed<MobileRoomLayout>({
        get: () => stored.value,
        set: (layout) => {
            stored.value = layout;
        },
    });

    // Player volume (0..1) and mute, applied to every player and kept across reloads.
    const storedVolume = useLocalStorage<number>(PLAYER_VOLUME_KEY, DEFAULT_PLAYER_VOLUME, {
        serializer: {
            read: (raw) => parsePlayerVolume(raw),
            write: (value) => String(value),
        },
        writeDefaults: false,
        listenToStorageChanges: false,
        flush: 'sync',
        onError: () => undefined,
    });
    const storedMuted = useLocalStorage<boolean>(PLAYER_MUTED_KEY, false, {
        serializer: {
            read: (raw) => parsePlayerMuted(raw),
            write: (value) => (value ? 'true' : 'false'),
        },
        writeDefaults: false,
        listenToStorageChanges: false,
        flush: 'sync',
        onError: () => undefined,
    });
    const playerVolume = computed<number>(() => storedVolume.value);
    const playerMuted = computed<boolean>(() => storedMuted.value);

    function setPlayerVolume(volume: number): void {
        storedVolume.value = Math.min(1, Math.max(0, volume));
    }

    function setPlayerMuted(muted: boolean): void {
        storedMuted.value = muted;
    }

    // Ambient light (the glow around the stage): on by default, per device.
    const storedAmbient = useLocalStorage<boolean>(AMBIENT_LIGHT_KEY, DEFAULT_AMBIENT_LIGHT, {
        serializer: {
            read: (raw) => parseAmbientLight(raw),
            write: (value) => (value ? 'on' : 'off'),
        },
        writeDefaults: false,
        listenToStorageChanges: false,
        flush: 'sync',
        onError: () => undefined,
    });
    const ambientLight = computed<boolean>({
        get: () => storedAmbient.value,
        set: (enabled) => {
            storedAmbient.value = enabled;
        },
    });

    // Subtitles: on/off by choice (null = no choice yet) and the preferred
    // language of the last track the viewer picked.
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

    // Shared pointer: activation, its key (used when activation is 'key'),
    // and whether this device shares a pointer at all.
    const storedActivation = useLocalStorage<PointerActivation>(
        POINTER_ACTIVATION_KEY,
        DEFAULT_POINTER_ACTIVATION,
        {
            serializer: {
                read: (raw) => parsePointerActivation(raw),
                write: (value) => value,
            },
            writeDefaults: false,
            listenToStorageChanges: false,
            flush: 'sync',
            onError: () => undefined,
        },
    );
    const storedPointerKey = useLocalStorage<string>(POINTER_KEY_KEY, DEFAULT_POINTER_KEY, {
        serializer: {
            read: (raw) => parsePointerKey(raw),
            write: (value) => value,
        },
        writeDefaults: false,
        listenToStorageChanges: false,
        flush: 'sync',
        onError: () => undefined,
    });
    const storedPointerSharing = useLocalStorage<boolean>(POINTER_SHARING_KEY, true, {
        serializer: {
            read: (raw) => parsePointerSharing(raw),
            write: (value) => (value ? 'on' : 'off'),
        },
        writeDefaults: false,
        listenToStorageChanges: false,
        flush: 'sync',
        onError: () => undefined,
    });
    const pointerActivation = computed<PointerActivation>({
        get: () => storedActivation.value,
        set: (activation) => {
            storedActivation.value = activation;
        },
    });
    const pointerKey = computed<string>(() => storedPointerKey.value);
    const pointerSharing = computed<boolean>({
        get: () => storedPointerSharing.value,
        set: (enabled) => {
            storedPointerSharing.value = enabled;
        },
    });

    // Sanitises the code (trimmed, length-capped) before it is stored.
    function setPointerKey(code: string): void {
        storedPointerKey.value = parsePointerKey(code);
    }

    // Desktop sidebar width, kept across reloads; a stored value outside the range is clamped.
    const storedSidebarWidth = useLocalStorage<number>(SIDEBAR_WIDTH_KEY, SIDEBAR_WIDTH_DEFAULT, {
        writeDefaults: false,
        listenToStorageChanges: false,
        flush: 'sync',
    });
    const sidebarWidth = computed<number>(() => {
        const stored = Number(storedSidebarWidth.value);
        return clampSidebarWidth(Number.isFinite(stored) ? stored : SIDEBAR_WIDTH_DEFAULT);
    });
    function setSidebarWidth(px: number): void {
        storedSidebarWidth.value = clampSidebarWidth(px);
    }

    return {
        mobileRoomLayout,
        sidebarWidth,
        setSidebarWidth,
        playerVolume,
        playerMuted,
        setPlayerVolume,
        setPlayerMuted,
        ambientLight,
        subtitlesEnabled,
        subtitleLanguage,
        setSubtitlesEnabled,
        setSubtitleLanguage,
        pointerActivation,
        pointerKey,
        pointerSharing,
        setPointerKey,
    };
});
