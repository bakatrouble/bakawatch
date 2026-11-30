import { describe, expect, it } from 'vitest';
import {
    decideSyncAction,
    type LocalPlayback,
    type RoomPlayback,
    toRoomPlayback,
} from '../src/sync';

function room(overrides: Partial<RoomPlayback> = {}): RoomPlayback {
    return {
        paused: false,
        positionSec: 5,
        playbackRate: 1,
        serverNowMs: 1000,
        itemId: 'item-1',
        wait: null,
        stallNotice: null,
        ...overrides,
    };
}

function local(overrides: Partial<LocalPlayback> = {}): LocalPlayback {
    return {
        paused: false,
        currentTimeSec: 5,
        playbackRate: 1,
        ended: false,
        durationSec: null,
        ...overrides,
    };
}

describe('decideSyncAction', () => {
    it('emits nothing when already converged', () => {
        const decision = decideSyncAction(local(), room(), 1000, 0);
        expect(decision.actions).toEqual([]);
        expect(decision.driftSec).toBe(0);
        expect(decision.expectedSec).toBe(5);
    });

    it('pauses when the room is paused but local is playing', () => {
        const decision = decideSyncAction(local(), room({ paused: true }), 1000, 0);
        expect(decision.actions).toContainEqual({ kind: 'pause' });
    });

    it('plays when the room is playing but local is paused', () => {
        const decision = decideSyncAction(local({ paused: true }), room(), 1000, 0);
        expect(decision.actions).toContainEqual({ kind: 'play' });
    });

    it('seeks past the drift threshold', () => {
        const decision = decideSyncAction(local({ currentTimeSec: 10 }), room(), 1000, 0);
        expect(decision.actions).toContainEqual({ kind: 'seek', targetSec: 5 });
        expect(decision.driftSec).toBe(5);
    });

    it('does not seek inside the threshold, even when ahead', () => {
        const decision = decideSyncAction(local({ currentTimeSec: 5.5 }), room(), 1000, 0);
        expect(decision.actions).not.toContainEqual({ kind: 'seek', targetSec: 5 });
    });

    it('catches up with a temporary rate while behind inside a wide threshold', () => {
        // rtt=4000 widens the seek threshold past the drift, reaching catch-up.
        const decision = decideSyncAction(local({ currentTimeSec: 3 }), room(), 1000, 4000);
        expect(decision.actions).toContainEqual({ kind: 'set-rate', rate: 1.4 });
    });

    it('restores the room rate once converged', () => {
        const decision = decideSyncAction(
            local({ currentTimeSec: 4.9, playbackRate: 1.4 }),
            room(),
            1000,
            0,
        );
        expect(decision.actions).toContainEqual({ kind: 'set-rate', rate: 1 });
    });

    it('holds a matching catch-up rate instead of flapping', () => {
        const decision = decideSyncAction(
            local({ currentTimeSec: 3, playbackRate: 1.4 }),
            room(),
            1000,
            4000,
        );
        expect(decision.actions).toEqual([]);
    });

    it('issues no play or seek when the local clip ended and the target is past its end', () => {
        // The reported loop: room runs at 580 s, the 10 s clip already ended.
        const decision = decideSyncAction(
            local({ paused: true, currentTimeSec: 10, ended: true, durationSec: 10 }),
            room({ positionSec: 580 }),
            1000,
            0,
        );
        expect(decision.actions).toEqual([]);
    });

    it('treats currentTime at the duration as ended even without the ended flag', () => {
        const decision = decideSyncAction(
            local({ paused: true, currentTimeSec: 10, durationSec: 10 }),
            room({ positionSec: 580 }),
            1000,
            0,
        );
        expect(decision.actions).toEqual([]);
    });

    it('suppresses play and seek at the end with an unknown duration too', () => {
        const decision = decideSyncAction(
            local({ paused: true, currentTimeSec: 10, ended: true, durationSec: null }),
            room({ positionSec: 580 }),
            1000,
            0,
        );
        expect(decision.actions).toEqual([]);
    });

    it('clamps a seek target to the local duration instead of chasing past the end', () => {
        const decision = decideSyncAction(
            local({ currentTimeSec: 5, durationSec: 10 }),
            room({ positionSec: 580 }),
            1000,
            0,
        );
        expect(decision.actions).toEqual([{ kind: 'seek', targetSec: 10 }]);
    });

    it('plays and seeks from 0 when the room reset after a media change', () => {
        // Ended 10 s clip, but the room (reset to 0 on select) targets the start.
        const decision = decideSyncAction(
            local({ paused: true, currentTimeSec: 10, ended: true, durationSec: 10 }),
            room({ positionSec: 0 }),
            1000,
            0,
        );
        expect(decision.actions).toContainEqual({ kind: 'play' });
        expect(decision.actions).toContainEqual({ kind: 'seek', targetSec: 0 });
    });

    it('keeps pausing a playing element when the room is paused at the end', () => {
        const decision = decideSyncAction(
            local({ currentTimeSec: 10, ended: true, durationSec: 10 }),
            room({ paused: true, positionSec: 10 }),
            1000,
            0,
        );
        expect(decision.actions).toContainEqual({ kind: 'pause' });
    });
});

describe('decideSyncAction while the local player buffers', () => {
    it('sends no drift seek while the local player is stalled', () => {
        // Far behind the room: a seek would restart the stall it is waiting out.
        const decision = decideSyncAction(
            local({ currentTimeSec: 1, buffering: true }),
            room(),
            1000,
            0,
        );
        expect(decision.actions.some((action) => action.kind === 'seek')).toBe(false);
        expect(decision.driftSec).toBe(-4);
    });

    it('sends no rate catch-up while stalled either', () => {
        const decision = decideSyncAction(
            local({ currentTimeSec: 3, buffering: true }),
            room(),
            1000,
            4000,
        );
        expect(decision.actions.some((action) => action.kind === 'set-rate')).toBe(false);
    });

    it('still pauses and plays while stalled', () => {
        const paused = decideSyncAction(
            local({ buffering: true }),
            room({ paused: true }),
            1000,
            0,
        );
        expect(paused.actions).toContainEqual({ kind: 'pause' });
        const playing = decideSyncAction(local({ paused: true, buffering: true }), room(), 1000, 0);
        expect(playing.actions).toContainEqual({ kind: 'play' });
    });

    it('seeks again once the stall ends', () => {
        const decision = decideSyncAction(
            local({ currentTimeSec: 1, buffering: false }),
            room(),
            1000,
            0,
        );
        expect(decision.actions).toContainEqual({ kind: 'seek', targetSec: 5 });
    });
});

describe('room wait wire parsing', () => {
    it('reads the wait block and the stall notice from the flattened frame', () => {
        const parsed = toRoomPlayback({
            type: 'room:control',
            paused: true,
            positionMs: 4000,
            serverNowMs: 1000,
            wait: { viewers: ['mod-1', 'owner-1'], capped: [] },
            stallNotice: { userIds: ['mod-2'], atMs: 900 },
        });
        expect(parsed?.wait).toEqual({ viewers: ['mod-1', 'owner-1'], capped: [] });
        expect(parsed?.stallNotice).toEqual({ userIds: ['mod-2'], atMs: 900 });
    });

    it('reads no wait for a frame without one', () => {
        const parsed = toRoomPlayback({
            type: 'room:control',
            paused: false,
            positionMs: 0,
            serverNowMs: 1,
        });
        expect(parsed?.wait).toBeNull();
        expect(parsed?.stallNotice).toBeNull();
    });

    it('drops a wait without viewers and malformed notices', () => {
        const frame = (extra: Record<string, unknown>) =>
            toRoomPlayback({
                type: 'room:control',
                paused: false,
                positionMs: 0,
                serverNowMs: 1,
                ...extra,
            });
        expect(frame({ wait: { viewers: [], capped: ['x'] } })?.wait).toBeNull();
        expect(frame({ wait: 'nope' })?.wait).toBeNull();
        expect(frame({ stallNotice: { userIds: ['a'] } })?.stallNotice).toBeNull();
        expect(frame({ stallNotice: { userIds: [], atMs: 1 } })?.stallNotice).toBeNull();
        expect(frame({ stallNotice: { userIds: ['a'], atMs: '1' } })?.stallNotice).toBeNull();
        expect(frame({ stallNotice: { userIds: [''], atMs: 1 } })?.stallNotice).toBeNull();
    });

    it('keeps only non-empty string ids and reads a missing capped list as none', () => {
        const parsed = toRoomPlayback({
            type: 'room:control',
            paused: false,
            positionMs: 0,
            serverNowMs: 1,
            wait: { viewers: ['mod-1', '', 7, 'owner-1'], capped: 'x' },
            stallNotice: { userIds: ['', 'mod-2', 3], atMs: 900 },
        });
        expect(parsed?.wait).toEqual({ viewers: ['mod-1', 'owner-1'], capped: [] });
        expect(parsed?.stallNotice).toEqual({ userIds: ['mod-2'], atMs: 900 });
    });
});
