import { describe, expect, it } from 'vitest';

import { describeAction } from '../../src/composables/actionLogLabel';
import type {
    ActionLogEntry,
    ActionPayloadMap,
    KnownAction,
    UnknownActionLogEntry,
} from '../../src/composables/actionLogParse';

function known<K extends KnownAction>(action: K, payload: ActionPayloadMap[K]): ActionLogEntry {
    return {
        action,
        actorUserId: null,
        actorUsername: null,
        at: '2023-11-14T22:13:20Z',
        error: null,
        id: 'r:1:0',
        known: true,
        payload,
        roomId: 'r',
    } as ActionLogEntry;
}

function unknown(action: string, payload: unknown = {}): UnknownActionLogEntry {
    return {
        action,
        actorUserId: null,
        actorUsername: null,
        at: '2023-11-14T22:13:20Z',
        error: null,
        id: 'r:1:0',
        known: false,
        payload,
        roomId: 'r',
    };
}

function paused(atMs: number) {
    return describeAction(known('playback:pause', { atMs }));
}

describe('describeAction', () => {
    it('translates seek with the target position', () => {
        expect(describeAction(known('playback:seek', { fromMs: 0, toMs: 42_000 }))).toBe(
            'Seeked to 0:42',
        );
    });

    it('translates pause and resume with the position', () => {
        expect(describeAction(known('playback:pause', { atMs: 0 }))).toBe('Paused at 0:00');
        expect(describeAction(known('playback:unpause', { atMs: 62_000 }))).toBe(
            'Playing from 1:02',
        );
    });

    it('formats positions as m:ss, and as h:mm:ss from one hour', () => {
        expect(paused(59_999)).toBe('Paused at 0:59');
        expect(paused(60_000)).toBe('Paused at 1:00');
        expect(paused(3_599_999)).toBe('Paused at 59:59');
        expect(paused(3_600_000)).toBe('Paused at 1:00:00');
        expect(paused(3_725_000)).toBe('Paused at 1:02:05');
    });

    it('shows a position it cannot read as --:--', () => {
        expect(describeAction(known('playback:pause', { atMs: Number.NaN }))).toBe(
            'Paused at --:--',
        );
        expect(describeAction(known('playback:pause', { atMs: Number.POSITIVE_INFINITY }))).toBe(
            'Paused at --:--',
        );
        expect(describeAction(known('playback:pause', { atMs: -1 }))).toBe('Paused at --:--');
        // The wire payload is cast, not validated: a null position arrives as-is.
        expect(describeAction(known('playback:pause', { atMs: null as unknown as number }))).toBe(
            'Paused at --:--',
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
                    error: 'resolver said no',
                    itemId: 'item-1',
                    status: 'error',
                }),
            ),
        ).toBe('Media could not be loaded: resolver said no');
    });

    it('no longer labels the removed video loop action', () => {
        // The server stopped emitting `playback:loop`; an old entry falls back.
        expect(describeAction(unknown('playback:loop', { nextMode: 'once', scope: 'video' }))).toBe(
            'Playback loop',
        );
    });

    it('falls back to a humanized code for unknown actions', () => {
        expect(describeAction(unknown('local-media:ready'))).toBe('Local media ready');
        expect(describeAction(unknown('playlist.select', { index: 1 }))).toBe('Playlist select');
    });

    it('humanizes separators in unknown codes and trims the ends', () => {
        expect(describeAction(unknown('room.cas'))).toBe('Room cas');
        expect(describeAction(unknown('room_cas-x.y'))).toBe('Room cas x y');
        expect(describeAction(unknown('.:room'))).toBe('Room');
        expect(describeAction(unknown('room-'))).toBe('Room');
    });
});
