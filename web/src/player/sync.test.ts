import { describe, expect, it } from 'vitest';
import { decideSyncAction, type LocalPlayback, type RoomPlayback } from './sync';

function room(overrides: Partial<RoomPlayback> = {}): RoomPlayback {
    return {
        paused: false,
        positionSec: 5,
        playbackRate: 1,
        serverNowMs: 1000,
        currentIndex: 0,
        itemId: 'item-1',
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
