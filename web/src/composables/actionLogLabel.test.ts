import { describe, expect, it } from 'vitest';
import { describeAction, formatPosition, humanizeCode } from './actionLogLabel';
import type { ActionLogEntry } from './actionLogParse';

function entry(action: string, payload: unknown = {}): ActionLogEntry {
    return {
        id: 'r:1:0',
        at: '2023-11-14T22:13:20Z',
        roomId: 'r',
        actorUserId: null,
        actorUsername: null,
        action,
        payload,
        error: null,
    };
}

describe('formatPosition', () => {
    it('formats m:ss and h:mm:ss', () => {
        expect(formatPosition(0)).toBe('0:00');
        expect(formatPosition(62_000)).toBe('1:02');
        expect(formatPosition(3_725_000)).toBe('1:02:05');
        expect(formatPosition(null)).toBe('--:--');
    });
});

describe('describeAction', () => {
    it('translates seek with the target position', () => {
        expect(describeAction(entry('playback:seek', { fromMs: 0, toMs: 42_000 }))).toBe(
            'Seeked to 0:42',
        );
    });

    it('translates advance by reason', () => {
        expect(describeAction(entry('playlist.advance', { reason: 'ended' }))).toBe(
            'Finished; next item started',
        );
        expect(describeAction(entry('playlist.advance', { reason: 'skip' }))).toBe(
            'Skipped; next item started',
        );
    });

    it('no longer labels the removed video loop action', () => {
        // The server stopped emitting `playback:loop`; an old entry falls back.
        expect(describeAction(entry('playback:loop', { scope: 'video', nextMode: 'once' }))).toBe(
            'Playback loop',
        );
    });

    it('falls back to a humanized code for unknown actions', () => {
        expect(describeAction(entry('local-media:ready'))).toBe('Local media ready');
        expect(humanizeCode('room.cas')).toBe('Room cas');
    });
});
