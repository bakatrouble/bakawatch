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

    return {
        mobileRoomLayout,
        setMobileRoomLayout,
        playerVolume,
        playerMuted,
        setPlayerVolume,
        setPlayerMuted,
        ambientLight,
        setAmbientLight,
    };
});
