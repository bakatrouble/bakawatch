import { describe, expect, it } from 'vitest';

import {
    formatLogTime,
    parseActionLog,
    parseActionLogEntry,
} from '../../src/composables/actionLogParse';

// One snapshot row as the server sends it: `at` is an RFC 3339 instant and
// `payload` is the typed detail of the action.
const ROW = {
    action: 'playback:seek',
    actorUserId: 'u1',
    actorUsername: 'Alice',
    at: '2023-11-14T22:13:20.123Z',
    payload: { fromMs: 0, toMs: 42_000 },
    roomId: 'room-1',
};

describe('parseActionLogEntry', () => {
    it('keeps the RFC 3339 instant as the entry time', () => {
        const entry = parseActionLogEntry(ROW, 'fallback', 0);
        expect(entry).not.toBeNull();
        expect(entry?.at).toBe(ROW.at);
        expect(entry?.id).toBe('room-1:2023-11-14T22:13:20.123Z:0');
    });

    it('types a known action payload', () => {
        const entry = parseActionLogEntry(ROW, 'fallback', 0);
        if (entry?.known !== true) {
            throw new Error('a known action parses as known');
        }
        expect(entry.action).toBe('playback:seek');
        expect(entry.payload).toEqual({ fromMs: 0, toMs: 42_000 });
        expect(entry.error).toBeNull();
    });

    it('keeps an unknown action payload raw', () => {
        const entry = parseActionLogEntry(
            { ...ROW, action: 'local-media:ready', payload: { localMediaId: 'm1' } },
            'fallback',
            0,
        );
        expect(entry?.known).toBe(false);
        if (!entry || entry.known) {
            throw new Error('an unknown action parses as unknown');
        }
        expect(entry.action).toBe('local-media:ready');
        expect(entry.payload).toEqual({ localMediaId: 'm1' });
    });

    it('treats a known action without an object payload as unknown', () => {
        for (const payload of [undefined, null, 'nope', [1, 2]]) {
            const entry = parseActionLogEntry({ ...ROW, payload }, 'r', 0);
            expect(entry?.known).toBe(false);
            if (!entry || entry.known) {
                throw new Error('no object payload means unknown');
            }
            expect(entry.payload).toEqual(payload ?? {});
        }
    });

    it('reads the error line out of the typed payload', () => {
        const failed = parseActionLogEntry(
            {
                ...ROW,
                action: 'playlist.resolve',
                payload: { error: 'resolver said no', itemId: 'item-1', status: 'error' },
            },
            'r',
            0,
        );
        expect(failed?.error).toBe('resolver said no');

        const ready = parseActionLogEntry(
            {
                ...ROW,
                action: 'playlist.resolve',
                payload: { itemId: 'item-1', status: 'ready' },
            },
            'r',
            1,
        );
        expect(ready?.error).toBeNull();

        const itemError = parseActionLogEntry(
            {
                ...ROW,
                action: 'playlist.item_error',
                payload: { error: 'player exploded', itemId: 'item-1' },
            },
            'r',
            2,
        );
        expect(itemError?.error).toBe('player exploded');
    });

    it('drops a row whose time is not an instant', () => {
        expect(parseActionLogEntry({ ...ROW, at: 1_700_000_000_123 }, 'r', 0)).toBeNull();
        expect(parseActionLogEntry({ ...ROW, at: 'not-a-date' }, 'r', 0)).toBeNull();
        expect(parseActionLogEntry({ ...ROW, at: undefined }, 'r', 0)).toBeNull();
    });

    it('falls back to the frame room id', () => {
        const { roomId: _omitted, ...withoutRoom } = ROW;
        expect(parseActionLogEntry(withoutRoom, 'room-2', 0)?.roomId).toBe('room-2');
    });
});

describe('parseActionLog', () => {
    it('keeps the valid rows in received order', () => {
        const entries = parseActionLog({
            actionLog: [ROW, { ...ROW, at: '2023-11-14T22:13:21Z' }, { ...ROW, at: 5 }],
            type: 'room:snapshot',
        });
        expect(entries.map((entry) => entry.at)).toEqual([
            '2023-11-14T22:13:20.123Z',
            '2023-11-14T22:13:21Z',
        ]);
    });

    it('answers an empty log when the field is not an array', () => {
        expect(parseActionLog({ type: 'room:snapshot' })).toEqual([]);
    });
});

function pad(value: number): string {
    return value.toString().padStart(2, '0');
}

describe('formatLogTime', () => {
    it('shows the local HH:MM:SS of the instant', () => {
        const date = new Date(ROW.at);
        expect(formatLogTime(ROW.at)).toBe(
            `${pad(date.getHours())}:${pad(date.getMinutes())}:${pad(date.getSeconds())}`,
        );
    });

    it('shows unparseable text as received', () => {
        expect(formatLogTime('nope')).toBe('nope');
    });
});
