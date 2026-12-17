import { useDevicePrefsStore } from '@bakawatch/shared/stores/device-prefs.ts';
import { createPinia, setActivePinia } from 'pinia';
import { beforeEach, describe, expect, it, vi } from 'vitest';

// The store persists through localStorage when a window exists. The node test
// environment has none, so a map-backed stub is installed before the store
// module loads (vueuse reads the window when it is imported).
const storage = vi.hoisted(() => {
    const map = new Map<string, string>();
    const local = {
        clear: () => map.clear(),
        getItem: (key: string) => map.get(key) ?? null,
        key: () => null,
        get length() {
            return map.size;
        },
        removeItem: (key: string) => {
            map.delete(key);
        },
        setItem: (key: string, value: string) => {
            map.set(key, value);
        },
    };
    // The stub is not a Storage instance, so vueuse listens for its custom
    // 'vueuse-storage' event (the same payload a native storage event carries).
    const listeners: ((event: unknown) => void)[] = [];
    Object.assign(globalThis, {
        document: { createElement: () => ({ style: {} }) },
        window: {
            addEventListener: (type: string, listener: (event: unknown) => void) => {
                if (type === 'vueuse-storage') {
                    listeners.push(listener);
                }
            },
            localStorage: local,
        },
    });
    // Another tab's write: the new raw value (null when removed) for one key,
    // stored as the shared localStorage would hold it, then announced.
    return Object.assign(map, {
        fireFromOtherTab(key: string, newValue: string | null) {
            if (newValue === null) {
                map.delete(key);
            } else {
                map.set(key, newValue);
            }
            for (const listener of listeners) {
                listener({ detail: { key, newValue, storageArea: local } });
            }
        },
    });
});

// The persisted keys, as the store writes them.
const KEYS = {
    activation: 'bakawatch.pointerActivation',
    ambient: 'bakawatch.ambientLight',
    language: 'bakawatch.subtitleLanguage',
    layout: 'bakawatch.mobileRoomLayout',
    muted: 'bakawatch.playerMuted',
    pointerKey: 'bakawatch.pointerKey',
    sharing: 'bakawatch.pointerSharing',
    subtitles: 'bakawatch.subtitlesEnabled',
    volume: 'bakawatch.playerVolume',
};

/** A fresh store instance that reads the given raw values at creation. */
function storeWith(stored: Record<string, string> = {}) {
    storage.clear();
    for (const [key, raw] of Object.entries(stored)) {
        storage.set(key, raw);
    }
    setActivePinia(createPinia());
    return useDevicePrefsStore();
}

function expectOutOfRangeVolumeReadsAsFull(prefs: ReturnType<typeof useDevicePrefsStore>): void {
    prefs.playerVolume = 1.7;
    expect(prefs.playerVolume).toBe(1);
    prefs.playerVolume = -2;
    expect(prefs.playerVolume).toBe(1);
    expect(storage.get(KEYS.volume)).toBe('1');
}

describe('device prefs store, mobile room layout', () => {
    it('defaults to the bottom sheet when nothing is stored', () => {
        expect(storeWith().mobileRoomLayout).toBe('sheet');
    });

    it('reads the side panel choice back', () => {
        expect(storeWith({ [KEYS.layout]: 'panel' }).mobileRoomLayout).toBe('panel');
    });

    it.each(['', 'drawer', '"panel"'])('treats corrupt stored value %j as the default', (raw) => {
        expect(storeWith({ [KEYS.layout]: raw }).mobileRoomLayout).toBe('sheet');
    });

    it('writes the chosen layout to storage', () => {
        const prefs = storeWith();
        prefs.mobileRoomLayout = 'panel';
        expect(storage.get(KEYS.layout)).toBe('panel');
        expect(prefs.mobileRoomLayout).toBe('panel');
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
        storage.set(KEYS.volume, 'loud');
        storage.set(KEYS.muted, 'maybe');
        const prefs = useDevicePrefsStore();
        expect(prefs.playerVolume).toBe(1);
        expect(prefs.playerMuted).toBe(false);
    });

    it.each(['', 'loud', 'NaN', 'Infinity', '1.5', '-0.1', '{"volume":0.5}'])(
        'treats corrupt or out-of-range stored volume %j as full volume',
        (raw) => {
            expect(storeWith({ [KEYS.volume]: raw }).playerVolume).toBe(1);
        },
    );

    it('reads the bounds 0 and 1 back', () => {
        expect(storeWith({ [KEYS.volume]: '0' }).playerVolume).toBe(0);
        expect(storeWith({ [KEYS.volume]: '1' }).playerVolume).toBe(1);
    });

    it.each(['', 'yes', '1'])('is not muted for corrupt stored mute value %j', (raw) => {
        expect(storeWith({ [KEYS.muted]: raw }).playerMuted).toBe(false);
    });

    it('reads only the stored true back as muted', () => {
        expect(storeWith({ [KEYS.muted]: 'true' }).playerMuted).toBe(true);
        expect(storeWith({ [KEYS.muted]: 'false' }).playerMuted).toBe(false);
    });

    it('writes volume and mute to storage on every change; out-of-range volume reads as full', () => {
        const prefs = useDevicePrefsStore();
        prefs.playerVolume = 0.4;
        prefs.playerMuted = true;
        expect(storage.get(KEYS.volume)).toBe('0.4');
        expect(storage.get(KEYS.muted)).toBe('true');
        expect(prefs.playerVolume).toBe(0.4);
        expect(prefs.playerMuted).toBe(true);

        expectOutOfRangeVolumeReadsAsFull(prefs);
        prefs.playerMuted = false;
        expect(storage.get(KEYS.muted)).toBe('false');
    });

    it('reads a stored choice back in a new store instance', () => {
        storage.set(KEYS.volume, '0.3');
        storage.set(KEYS.muted, 'true');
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

        prefs.ambientLight = false;
        expect(prefs.ambientLight).toBe(false);
        expect(storage.get(KEYS.ambient)).toBe('off');

        prefs.ambientLight = true;
        expect(storage.get(KEYS.ambient)).toBe('on');
    });

    it('reads a stored choice back in a new store instance', () => {
        storage.set(KEYS.ambient, 'off');
        setActivePinia(createPinia());
        const prefs = useDevicePrefsStore();
        expect(prefs.ambientLight).toBe(false);
    });

    it.each(['', 'true', '"off"'])('keeps the glow on for corrupt stored value %j', (raw) => {
        expect(storeWith({ [KEYS.ambient]: raw }).ambientLight).toBe(true);
    });
});

describe('device prefs store, subtitles', () => {
    it('keeps no stored choice when nothing is stored', () => {
        expect(storeWith().subtitlesEnabled).toBeNull();
    });

    it('reads on and off back', () => {
        expect(storeWith({ [KEYS.subtitles]: 'on' }).subtitlesEnabled).toBe('on');
        expect(storeWith({ [KEYS.subtitles]: 'off' }).subtitlesEnabled).toBe('off');
    });

    it.each(['', 'true', '"off"', 'OFF'])(
        'treats corrupt stored value %j as no stored choice',
        (raw) => {
            expect(storeWith({ [KEYS.subtitles]: raw }).subtitlesEnabled).toBeNull();
        },
    );

    it('writes the choice to storage', () => {
        const prefs = storeWith();
        prefs.subtitlesEnabled = 'off';
        expect(storage.get(KEYS.subtitles)).toBe('off');
        expect(prefs.subtitlesEnabled).toBe('off');
    });
});

describe('device prefs store, subtitle language', () => {
    it('keeps no stored choice when nothing is stored', () => {
        expect(storeWith().subtitleLanguage).toBeNull();
    });

    it('trims a stored tag or label', () => {
        expect(storeWith({ [KEYS.language]: 'es' }).subtitleLanguage).toBe('es');
        expect(storeWith({ [KEYS.language]: ' pt-BR ' }).subtitleLanguage).toBe('pt-BR');
        expect(storeWith({ [KEYS.language]: 'English' }).subtitleLanguage).toBe('English');
    });

    it.each(['', '   ', 'x'.repeat(65)])(
        'treats an empty or oversized stored value %j as no stored choice',
        (raw) => {
            expect(storeWith({ [KEYS.language]: raw }).subtitleLanguage).toBeNull();
        },
    );

    it('keeps a 64-character value', () => {
        expect(storeWith({ [KEYS.language]: 'x'.repeat(64) }).subtitleLanguage).toBe(
            'x'.repeat(64),
        );
    });

    it('stores the trimmed language and clears it for an empty one', () => {
        const prefs = storeWith();
        prefs.subtitleLanguage = ' es ';
        expect(storage.get(KEYS.language)).toBe('es');
        expect(prefs.subtitleLanguage).toBe('es');

        prefs.subtitleLanguage = '   ';
        expect(prefs.subtitleLanguage).toBeNull();
    });
});

describe('shared pointer preferences', () => {
    it('activation defaults to the right button', () => {
        expect(storeWith().pointerActivation).toBe('right');
    });

    it.each([
        ['middle', 'middle'],
        ['key', 'key'],
        ['left', 'right'],
        ['', 'right'],
    ])('stored activation %j reads as %j', (raw, expected) => {
        expect(storeWith({ [KEYS.activation]: raw }).pointerActivation).toBe(expected);
    });

    it('writes the activation to storage', () => {
        const prefs = storeWith();
        prefs.pointerActivation = 'middle';
        expect(storage.get(KEYS.activation)).toBe('middle');
        expect(prefs.pointerActivation).toBe('middle');
    });

    it('key defaults to KeyP', () => {
        expect(storeWith().pointerKey).toBe('KeyP');
    });

    it('key reads a trimmed KeyboardEvent.code; absent or empty is the default key', () => {
        expect(storeWith({ [KEYS.pointerKey]: ' KeyZ ' }).pointerKey).toBe('KeyZ');
        expect(storeWith({ [KEYS.pointerKey]: '  ' }).pointerKey).toBe('KeyP');
        expect(storeWith({ [KEYS.pointerKey]: 'x'.repeat(33) }).pointerKey).toBe('KeyP');
        expect(storeWith({ [KEYS.pointerKey]: 'x'.repeat(32) }).pointerKey).toBe('x'.repeat(32));
    });

    it('setPointerKey stores the trimmed code and rejects an oversized one', () => {
        const prefs = storeWith();
        prefs.pointerKey = ' KeyZ ';
        expect(storage.get(KEYS.pointerKey)).toBe('KeyZ');
        expect(prefs.pointerKey).toBe('KeyZ');

        prefs.pointerKey = 'x'.repeat(33);
        expect(prefs.pointerKey).toBe('KeyP');
    });

    it('sharing is on unless the stored value is off', () => {
        expect(storeWith().pointerSharing).toBe(true);
        expect(storeWith({ [KEYS.sharing]: 'on' }).pointerSharing).toBe(true);
        expect(storeWith({ [KEYS.sharing]: '' }).pointerSharing).toBe(true);
        expect(storeWith({ [KEYS.sharing]: 'off' }).pointerSharing).toBe(false);
    });

    it('writes sharing to storage on every change', () => {
        const prefs = storeWith();
        prefs.pointerSharing = false;
        expect(storage.get(KEYS.sharing)).toBe('off');
        expect(prefs.pointerSharing).toBe(false);

        prefs.pointerSharing = true;
        expect(storage.get(KEYS.sharing)).toBe('on');
    });
});

describe('device prefs store, another tab', () => {
    it('applies a valid change made in another tab', () => {
        const prefs = storeWith({ [KEYS.volume]: '1' });
        storage.fireFromOtherTab(KEYS.volume, '0.4');
        expect(prefs.playerVolume).toBe(0.4);
    });

    it('validates an out-of-range change the same way a stored value is', () => {
        const prefs = storeWith({ [KEYS.volume]: '0.4' });
        storage.fireFromOtherTab(KEYS.volume, '7');
        expect(prefs.playerVolume).toBe(1);
    });

    it('reads a removed key as the default', () => {
        const prefs = storeWith({ [KEYS.activation]: 'key' });
        storage.fireFromOtherTab(KEYS.activation, null);
        expect(prefs.pointerActivation).toBe('right');
    });

    it('does not write the default back when another tab removes the key', () => {
        storeWith({ [KEYS.layout]: 'panel' });
        storage.fireFromOtherTab(KEYS.layout, null);
        expect(storage.has(KEYS.layout)).toBe(false);
    });
});
