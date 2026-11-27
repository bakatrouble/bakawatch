import { describe, expect, it } from 'vitest';
import { formatLogTime, parseActionLog, parseActionLogEntry } from './actionLogParse';

// One snapshot row as the server sends it: `at` is an RFC 3339 instant.
const ROW = {
    at: '2023-11-14T22:13:20.123Z',
    roomId: 'room-1',
    actorUserId: 'u1',
    actorUsername: 'Alice',
    action: 'playback:seek',
    payload: { fromMs: 0, toMs: 42_000 },
};

describe('parseActionLogEntry', () => {
    it('keeps the RFC 3339 instant as the entry time', () => {
        const entry = parseActionLogEntry(ROW, 'fallback', 0);
        expect(entry).not.toBeNull();
        expect(entry?.at).toBe(ROW.at);
        expect(entry?.id).toBe('room-1:2023-11-14T22:13:20.123Z:0');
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
            type: 'room:snapshot',
            actionLog: [ROW, { ...ROW, at: '2023-11-14T22:13:21Z' }, { ...ROW, at: 5 }],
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

describe('formatLogTime', () => {
    it('shows the local HH:MM:SS of the instant', () => {
        const date = new Date(ROW.at);
        const pad = (n: number): string => n.toString().padStart(2, '0');
        expect(formatLogTime(ROW.at)).toBe(
            `${pad(date.getHours())}:${pad(date.getMinutes())}:${pad(date.getSeconds())}`,
        );
    });

    it('shows unparseable text as received', () => {
        expect(formatLogTime('nope')).toBe('nope');
    });
});
