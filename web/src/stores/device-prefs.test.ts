import { createPinia, setActivePinia } from 'pinia';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import {
    AMBIENT_LIGHT_KEY,
    DEFAULT_AMBIENT_LIGHT,
    DEFAULT_MOBILE_ROOM_LAYOUT,
    PLAYER_MUTED_KEY,
    PLAYER_VOLUME_KEY,
    parseAmbientLight,
    parseMobileRoomLayout,
    parsePlayerMuted,
    parsePlayerVolume,
    parsePointerActivation,
    parsePointerKey,
    parsePointerSharing,
    parseSubtitleEnabled,
    parseSubtitleLanguage,
    useDevicePrefsStore,
} from './device-prefs';

// The store persists through localStorage when a window exists. The node test
// environment has none, so a map-backed stub is installed before the store
// module loads (vueuse reads the window when it is imported).
const storage = vi.hoisted(() => {
    const map = new Map<string, string>();
    const local = {
        getItem: (key: string) => map.get(key) ?? null,
        setItem: (key: string, value: string) => {
            map.set(key, value);
        },
        removeItem: (key: string) => {
            map.delete(key);
        },
        clear: () => map.clear(),
        key: () => null,
        get length() {
            return map.size;
        },
    };
    Object.assign(globalThis, {
        window: { localStorage: local },
        document: { createElement: () => ({ style: {} }) },
    });
    return map;
});

describe('parseMobileRoomLayout', () => {
    it('defaults to the bottom sheet when nothing is stored', () => {
        expect(parseMobileRoomLayout(null)).toBe('sheet');
        expect(DEFAULT_MOBILE_ROOM_LAYOUT).toBe('sheet');
    });

    it('reads the side panel choice back', () => {
        expect(parseMobileRoomLayout('panel')).toBe('panel');
    });

    it('treats a corrupt value as the default', () => {
        expect(parseMobileRoomLayout('')).toBe('sheet');
        expect(parseMobileRoomLayout('drawer')).toBe('sheet');
        expect(parseMobileRoomLayout('"panel"')).toBe('sheet');
    });
});

describe('parseSubtitleEnabled', () => {
    it('keeps no stored choice when nothing is stored', () => {
        expect(parseSubtitleEnabled(null)).toBeNull();
    });

    it('reads on and off back', () => {
        expect(parseSubtitleEnabled('on')).toBe('on');
        expect(parseSubtitleEnabled('off')).toBe('off');
    });

    it('treats a corrupt value as no stored choice', () => {
        expect(parseSubtitleEnabled('')).toBeNull();
        expect(parseSubtitleEnabled('true')).toBeNull();
        expect(parseSubtitleEnabled('"off"')).toBeNull();
        expect(parseSubtitleEnabled('OFF')).toBeNull();
    });
});

describe('parseSubtitleLanguage', () => {
    it('keeps no stored choice when nothing is stored', () => {
        expect(parseSubtitleLanguage(null)).toBeNull();
    });

    it('trims a stored tag or label', () => {
        expect(parseSubtitleLanguage('es')).toBe('es');
        expect(parseSubtitleLanguage(' pt-BR ')).toBe('pt-BR');
        expect(parseSubtitleLanguage('English')).toBe('English');
    });

    it('treats an empty or oversized value as no stored choice', () => {
        expect(parseSubtitleLanguage('')).toBeNull();
        expect(parseSubtitleLanguage('   ')).toBeNull();
        expect(parseSubtitleLanguage('x'.repeat(65))).toBeNull();
        expect(parseSubtitleLanguage('x'.repeat(64))).toBe('x'.repeat(64));
    });
});

describe('parsePlayerVolume', () => {
    it('defaults to full volume when nothing is stored', () => {
        expect(parsePlayerVolume(null)).toBe(1);
        expect(parsePlayerVolume('')).toBe(1);
    });

    it('reads a stored volume in 0..1 back', () => {
        expect(parsePlayerVolume('0.25')).toBe(0.25);
        expect(parsePlayerVolume('0')).toBe(0);
        expect(parsePlayerVolume('1')).toBe(1);
    });

    it('treats corrupt or out-of-range values as full volume', () => {
        expect(parsePlayerVolume('loud')).toBe(1);
        expect(parsePlayerVolume('NaN')).toBe(1);
        expect(parsePlayerVolume('Infinity')).toBe(1);
        expect(parsePlayerVolume('1.5')).toBe(1);
        expect(parsePlayerVolume('-0.1')).toBe(1);
        expect(parsePlayerVolume('{"volume":0.5}')).toBe(1);
    });
});

describe('parsePlayerMuted', () => {
    it('is not muted when nothing is stored or the value is corrupt', () => {
        expect(parsePlayerMuted(null)).toBe(false);
        expect(parsePlayerMuted('')).toBe(false);
        expect(parsePlayerMuted('yes')).toBe(false);
        expect(parsePlayerMuted('1')).toBe(false);
    });

    it('reads only the stored true back as muted', () => {
        expect(parsePlayerMuted('true')).toBe(true);
        expect(parsePlayerMuted('false')).toBe(false);
    });
});

describe('parseAmbientLight', () => {
    it('is on when nothing is stored', () => {
        expect(parseAmbientLight(null)).toBe(true);
        expect(DEFAULT_AMBIENT_LIGHT).toBe(true);
    });

    it('reads the stored on and off back', () => {
        expect(parseAmbientLight('on')).toBe(true);
        expect(parseAmbientLight('off')).toBe(false);
    });

    it('treats a corrupt value as on', () => {
        expect(parseAmbientLight('')).toBe(true);
        expect(parseAmbientLight('true')).toBe(true);
        expect(parseAmbientLight('"off"')).toBe(true);
    });
});

describe('device prefs store, player volume', () => {
    beforeEach(() => {
        storage.clear();
        setActivePinia(createPinia());
    });

    it('starts at full volume, not muted, when nothing is stored', () => {
        const prefs = useDevicePrefsStore();
        expect(prefs.playerVolume).toBe(1);
        expect(prefs.playerMuted).toBe(false);
    });

    it('falls back to the defaults for corrupt stored values', () => {
        storage.set(PLAYER_VOLUME_KEY, 'loud');
        storage.set(PLAYER_MUTED_KEY, 'maybe');
        const prefs = useDevicePrefsStore();
        expect(prefs.playerVolume).toBe(1);
        expect(prefs.playerMuted).toBe(false);
    });

    it('writes volume and mute to storage on every change, clamped to 0..1', () => {
        const prefs = useDevicePrefsStore();
        prefs.setPlayerVolume(0.4);
        prefs.setPlayerMuted(true);
        expect(storage.get(PLAYER_VOLUME_KEY)).toBe('0.4');
        expect(storage.get(PLAYER_MUTED_KEY)).toBe('true');
        expect(prefs.playerVolume).toBe(0.4);
        expect(prefs.playerMuted).toBe(true);

        prefs.setPlayerVolume(1.7);
        expect(prefs.playerVolume).toBe(1);
        prefs.setPlayerVolume(-2);
        expect(storage.get(PLAYER_VOLUME_KEY)).toBe('0');
        prefs.setPlayerMuted(false);
        expect(storage.get(PLAYER_MUTED_KEY)).toBe('false');
    });

    it('reads a stored choice back in a new store instance', () => {
        storage.set(PLAYER_VOLUME_KEY, '0.3');
        storage.set(PLAYER_MUTED_KEY, 'true');
        setActivePinia(createPinia());
        const prefs = useDevicePrefsStore();
        expect(prefs.playerVolume).toBe(0.3);
        expect(prefs.playerMuted).toBe(true);
    });
});

describe('device prefs store, ambient light', () => {
    beforeEach(() => {
        storage.clear();
        setActivePinia(createPinia());
    });

    it('is on by default and writes every change to storage', () => {
        const prefs = useDevicePrefsStore();
        expect(prefs.ambientLight).toBe(true);

        prefs.setAmbientLight(false);
        expect(prefs.ambientLight).toBe(false);
        expect(storage.get(AMBIENT_LIGHT_KEY)).toBe('off');

        prefs.setAmbientLight(true);
        expect(storage.get(AMBIENT_LIGHT_KEY)).toBe('on');
    });

    it('reads a stored choice back in a new store instance', () => {
        storage.set(AMBIENT_LIGHT_KEY, 'off');
        setActivePinia(createPinia());
        const prefs = useDevicePrefsStore();
        expect(prefs.ambientLight).toBe(false);
    });
});

describe('shared pointer preferences (SYNC-270)', () => {
    it('activation reads right, middle or key; anything else is the right button', () => {
        expect(parsePointerActivation(null)).toBe('right');
        expect(parsePointerActivation('middle')).toBe('middle');
        expect(parsePointerActivation('key')).toBe('key');
        expect(parsePointerActivation('left')).toBe('right');
    });

    it('key reads a trimmed KeyboardEvent.code; absent or empty is the default key', () => {
        expect(parsePointerKey(null)).toBe('KeyP');
        expect(parsePointerKey('  ')).toBe('KeyP');
        expect(parsePointerKey(' KeyZ ')).toBe('KeyZ');
        expect(parsePointerKey('x'.repeat(33))).toBe('KeyP');
    });

    it('sharing is on unless the stored value is off', () => {
        expect(parsePointerSharing(null)).toBe(true);
        expect(parsePointerSharing('on')).toBe(true);
        expect(parsePointerSharing('off')).toBe(false);
    });
});
