import { describe, expect, it } from 'vitest';
import { describeAction, formatPosition, humanizeCode } from './actionLogLabel';
import type {
    ActionLogEntry,
    ActionPayloadMap,
    KnownAction,
    UnknownActionLogEntry,
} from './actionLogParse';

function known<K extends KnownAction>(action: K, payload: ActionPayloadMap[K]): ActionLogEntry {
    return {
        id: 'r:1:0',
        at: '2023-11-14T22:13:20Z',
        roomId: 'r',
        actorUserId: null,
        actorUsername: null,
        action,
        known: true,
        payload,
        error: null,
    } as ActionLogEntry;
}

function unknown(action: string, payload: unknown = {}): UnknownActionLogEntry {
    return {
        id: 'r:1:0',
        at: '2023-11-14T22:13:20Z',
        roomId: 'r',
        actorUserId: null,
        actorUsername: null,
        action,
        known: false,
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
        expect(formatPosition(Number.NaN)).toBe('--:--');
    });
});

describe('describeAction', () => {
    it('translates seek with the target position', () => {
        expect(describeAction(known('playback:seek', { fromMs: 0, toMs: 42_000 }))).toBe(
            'Seeked to 0:42',
        );
    });

    it('translates advance by reason', () => {
        expect(
            describeAction(known('playlist.advance', { itemId: 'item-1', reason: 'ended' })),
        ).toBe('Finished; next item started');
        expect(
            describeAction(known('playlist.advance', { itemId: 'item-1', reason: 'skip' })),
        ).toBe('Skipped; next item started');
    });

    it('shows the resolver error from the typed payload', () => {
        expect(
            describeAction(
                known('playlist.resolve', {
                    itemId: 'item-1',
                    status: 'error',
                    error: 'resolver said no',
                }),
            ),
        ).toBe('Media could not be loaded: resolver said no');
    });

    it('no longer labels the removed video loop action', () => {
        // The server stopped emitting `playback:loop`; an old entry falls back.
        expect(describeAction(unknown('playback:loop', { scope: 'video', nextMode: 'once' }))).toBe(
            'Playback loop',
        );
    });

    it('falls back to a humanized code for unknown actions', () => {
        expect(describeAction(unknown('local-media:ready'))).toBe('Local media ready');
        expect(describeAction(unknown('playlist.select', { index: 1 }))).toBe('Playlist select');
        expect(humanizeCode('room.cas')).toBe('Room cas');
    });
});
