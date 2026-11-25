// Device-local preferences (localStorage only, no server field). One store
// instance is shared by the Settings dialog and the room page, so a change
// applies in the open room without a reload.

import { useLocalStorage } from '@vueuse/core';
import { defineStore } from 'pinia';
import { computed } from 'vue';

export const MOBILE_ROOM_LAYOUT_KEY = 'bakawatch.mobileRoomLayout';
export const PLAYER_VOLUME_KEY = 'bakawatch.playerVolume';
export const PLAYER_MUTED_KEY = 'bakawatch.playerMuted';
export const AMBIENT_LIGHT_KEY = 'bakawatch.ambientLight';
export const SUBTITLES_ENABLED_KEY = 'bakawatch.subtitlesEnabled';
export const SUBTITLE_LANGUAGE_KEY = 'bakawatch.subtitleLanguage';
export const POINTER_ACTIVATION_KEY = 'bakawatch.pointerActivation';
export const POINTER_KEY_KEY = 'bakawatch.pointerKey';
export const POINTER_SHARING_KEY = 'bakawatch.pointerSharing';

// 'sheet': the sidebar opens as a bottom sheet under the video (default).
// 'panel': the sidebar slides in from the right and pushes the video.
export type MobileRoomLayout = 'sheet' | 'panel';

export const DEFAULT_MOBILE_ROOM_LAYOUT: MobileRoomLayout = 'sheet';

/** Any stored value other than 'panel' (absent, corrupt) reads as the default. */
export function parseMobileRoomLayout(stored: string | null): MobileRoomLayout {
    return stored === 'panel' ? 'panel' : DEFAULT_MOBILE_ROOM_LAYOUT;
}

export const DEFAULT_PLAYER_VOLUME = 1;

/** A stored volume in 0..1; anything else (absent, corrupt, out of range) is full volume. */
export function parsePlayerVolume(stored: string | null): number {
    if (stored === null || stored.trim() === '') {
        return DEFAULT_PLAYER_VOLUME;
    }
    const volume = Number(stored);
    return Number.isFinite(volume) && volume >= 0 && volume <= 1 ? volume : DEFAULT_PLAYER_VOLUME;
}

/** Only the exact stored 'true' is muted; anything else (absent, corrupt) is not muted. */
export function parsePlayerMuted(stored: string | null): boolean {
    return stored === 'true';
}

export const DEFAULT_AMBIENT_LIGHT = true;

/** Only the stored 'off' turns the glow off; anything else (absent, corrupt) keeps it on. */
export function parseAmbientLight(stored: string | null): boolean {
    return stored !== 'off';
}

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

// Shared pointer (`cursor:point`): the button or key that holds the pointer
// active over the video. 'right' (default) and 'middle' are mouse buttons;
// 'key' holds the `pointerKey` (a KeyboardEvent.code) instead.
export type PointerActivation = 'right' | 'middle' | 'key';

export const DEFAULT_POINTER_ACTIVATION: PointerActivation = 'right';
export const DEFAULT_POINTER_KEY = 'KeyP';
const MAX_POINTER_KEY_CHARS = 32;

/** 'middle'/'key' read as themselves; absent or corrupt reads as the right button. */
export function parsePointerActivation(stored: string | null): PointerActivation {
    return stored === 'middle' || stored === 'key' ? stored : DEFAULT_POINTER_ACTIVATION;
}

/** A KeyboardEvent.code string; absent, empty or corrupt reads as the default key. */
export function parsePointerKey(stored: string | null): string {
    const value = stored?.trim() ?? '';
    return value === '' || value.length > MAX_POINTER_KEY_CHARS ? DEFAULT_POINTER_KEY : value;
}

/** Only the stored 'off' turns sharing off; anything else (absent, corrupt) keeps it on. */
export function parsePointerSharing(stored: string | null): boolean {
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
    const mobileRoomLayout = computed<MobileRoomLayout>(() => stored.value);

    function setMobileRoomLayout(layout: MobileRoomLayout): void {
        stored.value = layout;
    }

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
    const ambientLight = computed<boolean>(() => storedAmbient.value);

    function setAmbientLight(enabled: boolean): void {
        storedAmbient.value = enabled;
    }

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
    const pointerActivation = computed<PointerActivation>(() => storedActivation.value);
    const pointerKey = computed<string>(() => storedPointerKey.value);
    const pointerSharing = computed<boolean>(() => storedPointerSharing.value);

    function setPointerActivation(activation: PointerActivation): void {
        storedActivation.value = activation;
    }

    function setPointerKey(code: string): void {
        storedPointerKey.value = parsePointerKey(code);
    }

    function setPointerSharing(enabled: boolean): void {
        storedPointerSharing.value = enabled;
    }

    return {
        mobileRoomLayout,
        setMobileRoomLayout,
        playerVolume,
        playerMuted,
        setPlayerVolume,
        setPlayerMuted,
        ambientLight,
        setAmbientLight,
        subtitlesEnabled,
        subtitleLanguage,
        setSubtitlesEnabled,
        setSubtitleLanguage,
        pointerActivation,
        pointerKey,
        pointerSharing,
        setPointerActivation,
        setPointerKey,
        setPointerSharing,
    };
});
