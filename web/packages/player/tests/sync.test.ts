import { describe, expect, it } from 'vitest';

import {
    type LocalPlayback,
    type RoomPlayback,
    decideSyncAction,
    toRoomPlayback,
} from '../src/sync';

function room(overrides: Partial<RoomPlayback> = {}): RoomPlayback {
    return {
        itemId: 'item-1',
        paused: false,
        playbackRate: 1,
        positionSec: 5,
        serverNowMs: 1000,
        stallNotice: null,
        wait: null,
        ...overrides,
    };
}

function local(overrides: Partial<LocalPlayback> = {}): LocalPlayback {
    return {
        currentTimeSec: 5,
        durationSec: null,
        ended: false,
        paused: false,
        playbackRate: 1,
        ...overrides,
    };
}

function frame(extra: Record<string, unknown>) {
    return toRoomPlayback({
        paused: false,
        positionMs: 0,
        serverNowMs: 1,
        type: 'room:control',
        ...extra,
    });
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
            local({ currentTimeSec: 10, durationSec: 10, ended: true, paused: true }),
            room({ positionSec: 580 }),
            1000,
            0,
        );
        expect(decision.actions).toEqual([]);
    });

    it('treats currentTime at the duration as ended even without the ended flag', () => {
        const decision = decideSyncAction(
            local({ currentTimeSec: 10, durationSec: 10, paused: true }),
            room({ positionSec: 580 }),
            1000,
            0,
        );
        expect(decision.actions).toEqual([]);
    });
});

describe('decideSyncAction at the end of a clip', () => {
    it('suppresses play and seek at the end with an unknown duration too', () => {
        const decision = decideSyncAction(
            local({ currentTimeSec: 10, durationSec: null, ended: true, paused: true }),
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
            local({ currentTimeSec: 10, durationSec: 10, ended: true, paused: true }),
            room({ positionSec: 0 }),
            1000,
            0,
        );
        expect(decision.actions).toContainEqual({ kind: 'play' });
        expect(decision.actions).toContainEqual({ kind: 'seek', targetSec: 0 });
    });

    it('keeps pausing a playing element when the room is paused at the end', () => {
        const decision = decideSyncAction(
            local({ currentTimeSec: 10, durationSec: 10, ended: true }),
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
            local({ buffering: true, currentTimeSec: 1 }),
            room(),
            1000,
            0,
        );
        expect(decision.actions.some((action) => action.kind === 'seek')).toBe(false);
        expect(decision.driftSec).toBe(-4);
    });

    it('sends no rate catch-up while stalled either', () => {
        const decision = decideSyncAction(
            local({ buffering: true, currentTimeSec: 3 }),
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
        const playing = decideSyncAction(local({ buffering: true, paused: true }), room(), 1000, 0);
        expect(playing.actions).toContainEqual({ kind: 'play' });
    });

    it('seeks again once the stall ends', () => {
        const decision = decideSyncAction(
            local({ buffering: false, currentTimeSec: 1 }),
            room(),
            1000,
            0,
        );
        expect(decision.actions).toContainEqual({ kind: 'seek', targetSec: 5 });
    });
});

describe('room:control clock parsing', () => {
    it('reads a normal playback frame unchanged', () => {
        const parsed = toRoomPlayback({
            paused: false,
            playbackRate: 1.5,
            positionMs: 12_500,
            serverNowMs: 1000,
            type: 'room:control',
        });
        expect(parsed).toMatchObject({
            paused: false,
            playbackRate: 1.5,
            positionSec: 12.5,
            serverNowMs: 1000,
        });
    });

    it('returns null for a frame without a boolean paused field', () => {
        expect(frame({ paused: undefined })).toBeNull();
        expect(frame({ paused: 'yes' })).toBeNull();
        expect(frame({ paused: 0 })).toBeNull();
    });

    it('returns null for a position-only frame with no play state', () => {
        expect(
            toRoomPlayback({ positionMs: 7000, serverNowMs: 1, type: 'room:control' }),
        ).toBeNull();
    });

    it('returns null for a paused frame that carries no position', () => {
        expect(toRoomPlayback({ paused: true, serverNowMs: 1, type: 'room:control' })).toBeNull();
    });

    it('accepts positionSec when positionMs is absent', () => {
        expect(frame({ paused: true, positionMs: undefined, positionSec: 3 })).toMatchObject({
            paused: true,
            positionSec: 3,
        });
    });
});

describe('room wait wire parsing', () => {
    it('reads the wait block and the stall notice from the flattened frame', () => {
        const parsed = toRoomPlayback({
            paused: true,
            positionMs: 4000,
            serverNowMs: 1000,
            stallNotice: { atMs: 900, userIds: ['mod-2'] },
            type: 'room:control',
            wait: { capped: [], viewers: ['mod-1', 'owner-1'] },
        });
        expect(parsed?.wait).toEqual({ capped: [], viewers: ['mod-1', 'owner-1'] });
        expect(parsed?.stallNotice).toEqual({ atMs: 900, userIds: ['mod-2'] });
    });

    it('reads no wait for a frame without one', () => {
        const parsed = toRoomPlayback({
            paused: false,
            positionMs: 0,
            serverNowMs: 1,
            type: 'room:control',
        });
        expect(parsed?.wait).toBeNull();
        expect(parsed?.stallNotice).toBeNull();
    });

    it('drops a wait without viewers and malformed notices', () => {
        expect(frame({ wait: { capped: ['x'], viewers: [] } })?.wait).toBeNull();
        expect(frame({ wait: 'nope' })?.wait).toBeNull();
        expect(frame({ stallNotice: { userIds: ['a'] } })?.stallNotice).toBeNull();
        expect(frame({ stallNotice: { atMs: 1, userIds: [] } })?.stallNotice).toBeNull();
        expect(frame({ stallNotice: { atMs: '1', userIds: ['a'] } })?.stallNotice).toBeNull();
        expect(frame({ stallNotice: { atMs: 1, userIds: [''] } })?.stallNotice).toBeNull();
    });

    it('keeps only non-empty string ids and reads a missing capped list as none', () => {
        const parsed = toRoomPlayback({
            paused: false,
            positionMs: 0,
            serverNowMs: 1,
            stallNotice: { atMs: 900, userIds: ['', 'mod-2', 3] },
            type: 'room:control',
            wait: { capped: 'x', viewers: ['mod-1', '', 7, 'owner-1'] },
        });
        expect(parsed?.wait).toEqual({ capped: [], viewers: ['mod-1', 'owner-1'] });
        expect(parsed?.stallNotice).toEqual({ atMs: 900, userIds: ['mod-2'] });
    });
});
