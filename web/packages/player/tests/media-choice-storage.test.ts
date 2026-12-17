import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { loadMediaChoice, saveMediaChoice } from '../src/media-choice-storage';

const PREFIX = 'bakawatch.mediaChoice:';
const INDEX = 'bakawatch.mediaChoice.index';
const CHOICE = { audioTrackId: 'en', streamId: null, textTrackId: 'sub-1' };

function memoryStorage(): Storage {
    const store = new Map<string, string>();
    return {
        clear: () => {
            store.clear();
        },
        getItem: (key: string) => store.get(key) ?? null,
        key: (index: number) => [...store.keys()][index] ?? null,
        get length() {
            return store.size;
        },
        removeItem: (key: string) => {
            store.delete(key);
        },
        setItem: (key: string, value: string) => {
            store.set(key, value);
        },
    };
}

let storage = memoryStorage();

beforeEach(() => {
    storage = memoryStorage();
    vi.stubGlobal('localStorage', storage);
});

afterEach(() => {
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
});

function indexed(): string[] {
    return JSON.parse(storage.getItem(INDEX) ?? '[]') as string[];
}

describe('saveMediaChoice and loadMediaChoice', () => {
    it('round-trips one item of one room', () => {
        saveMediaChoice('room', 'item', CHOICE);
        expect(loadMediaChoice('room', 'item')).toEqual(CHOICE);
        expect(loadMediaChoice('room', 'other')).toBeNull();
    });

    it('evicts the oldest saved choices past the cap', () => {
        for (let index = 0; index < 301; index += 1) {
            saveMediaChoice('room', `item-${index}`, CHOICE);
        }
        expect(loadMediaChoice('room', 'item-0')).toBeNull();
        expect(loadMediaChoice('room', 'item-1')).toEqual(CHOICE);
        expect(loadMediaChoice('room', 'item-300')).toEqual(CHOICE);
        expect(indexed()).toHaveLength(300);
        expect(storage.length).toBe(301);
    });

    it('keeps a choice that was saved again after older ones', () => {
        for (let index = 0; index < 300; index += 1) {
            saveMediaChoice('room', `item-${index}`, CHOICE);
        }
        saveMediaChoice('room', 'item-0', CHOICE);
        saveMediaChoice('room', 'fresh', CHOICE);
        expect(loadMediaChoice('room', 'item-0')).toEqual(CHOICE);
        expect(loadMediaChoice('room', 'item-1')).toBeNull();
    });

    it('rebuilds the index from storage when it is corrupt, and logs it', () => {
        const error = vi.spyOn(console, 'error').mockImplementation(() => {});
        saveMediaChoice('room', 'a', CHOICE);
        storage.setItem(INDEX, '{not json');
        saveMediaChoice('room', 'b', CHOICE);
        expect(error).toHaveBeenCalled();
        expect(indexed().toSorted()).toEqual([`${PREFIX}room:a`, `${PREFIX}room:b`]);
    });

    it('drops an indexed key that storage no longer holds', () => {
        saveMediaChoice('room', 'gone', CHOICE);
        storage.removeItem(`${PREFIX}room:gone`);
        saveMediaChoice('room', 'kept', CHOICE);
        expect(indexed()).toEqual([`${PREFIX}room:kept`]);
    });

    it('logs and does not throw when storage refuses the write', () => {
        const error = vi.spyOn(console, 'error').mockImplementation(() => {});
        vi.spyOn(storage, 'setItem').mockImplementation(() => {
            throw new DOMException('full', 'QuotaExceededError');
        });
        expect(() => {
            saveMediaChoice('room', 'item', CHOICE);
        }).not.toThrow();
        expect(error).toHaveBeenCalledTimes(1);
    });
});
