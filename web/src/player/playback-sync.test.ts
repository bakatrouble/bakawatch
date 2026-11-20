import { describe, expect, it } from 'vitest';
import {
    CATCH_UP_CLEAR_SEC,
    CATCH_UP_MAX_SEC,
    catchUpRate,
    DRIFT_THRESHOLD_SEC,
    driftThresholdSec,
    expectedTimeSec,
    isBeyondThreshold,
    isRemoteSeekActive,
} from './playback-sync';

describe('expectedTimeSec', () => {
    it('holds the anchor while paused regardless of wall time', () => {
        const state = { paused: true, playbackRate: 1, timelineAnchorMs: 5000, serverNowMs: 1000 };
        expect(expectedTimeSec(state, 99_999)).toBe(5);
    });

    it('clamps a negative anchor to zero', () => {
        const state = { paused: true, playbackRate: 1, timelineAnchorMs: -500, serverNowMs: 1000 };
        expect(expectedTimeSec(state, 1000)).toBe(0);
    });

    it('advances the anchor by elapsed time times the rate', () => {
        const state = {
            paused: false,
            playbackRate: 1,
            timelineAnchorMs: 10_000,
            serverNowMs: 20_000,
        };
        expect(expectedTimeSec(state, 25_000)).toBe(15);
    });

    it('scales elapsed time by a faster room rate', () => {
        const state = {
            paused: false,
            playbackRate: 2,
            timelineAnchorMs: 10_000,
            serverNowMs: 20_000,
        };
        expect(expectedTimeSec(state, 25_000)).toBe(20);
    });

    it('does not go backwards when now precedes the server stamp', () => {
        const state = {
            paused: false,
            playbackRate: 1,
            timelineAnchorMs: 10_000,
            serverNowMs: 20_000,
        };
        expect(expectedTimeSec(state, 19_000)).toBe(10);
    });
});

describe('driftThresholdSec', () => {
    it('never drops below the floor', () => {
        expect(driftThresholdSec(0)).toBe(DRIFT_THRESHOLD_SEC);
        expect(driftThresholdSec(-100)).toBe(DRIFT_THRESHOLD_SEC);
        expect(driftThresholdSec(200)).toBe(DRIFT_THRESHOLD_SEC);
    });

    it('grows with half-RTT past the floor', () => {
        expect(driftThresholdSec(2000)).toBe(1.25);
    });

    it('treats non-finite RTT as zero', () => {
        expect(driftThresholdSec(Number.NaN)).toBe(DRIFT_THRESHOLD_SEC);
        expect(driftThresholdSec(Number.POSITIVE_INFINITY)).toBe(DRIFT_THRESHOLD_SEC);
    });

    it('honours a custom base above the latency term', () => {
        expect(driftThresholdSec(0, 2)).toBe(2);
        expect(driftThresholdSec(0, 0.2)).toBe(0.25);
    });
});

describe('isBeyondThreshold', () => {
    it('is true only past the threshold', () => {
        expect(isBeyondThreshold(10, 5, 0.8)).toBe(true);
        expect(isBeyondThreshold(5.8, 5, 0.8)).toBe(false);
        expect(isBeyondThreshold(5, 5, 0.8)).toBe(false);
    });

    it('is symmetric for ahead and behind drift', () => {
        expect(isBeyondThreshold(3, 5, 0.8)).toBe(true);
        expect(isBeyondThreshold(4.5, 5, 0.8)).toBe(false);
    });

    it('never fires on non-finite inputs', () => {
        expect(isBeyondThreshold(Number.NaN, 5, 0.8)).toBe(false);
        expect(isBeyondThreshold(5, Number.POSITIVE_INFINITY, 0.8)).toBe(false);
        expect(isBeyondThreshold(Number.NaN, Number.NaN, 0.8)).toBe(false);
    });
});

describe('catchUpRate', () => {
    it('rejects unusable inputs', () => {
        expect(catchUpRate(1, Number.NaN)).toBeNull();
        expect(catchUpRate(Number.NaN, -1.5)).toBeNull();
        expect(catchUpRate(0, -1.5)).toBeNull();
        expect(catchUpRate(-1, -1.5)).toBeNull();
    });

    it('holds the current rate for drift inside the threshold', () => {
        expect(catchUpRate(1, -0.5)).toBeNull();
        expect(catchUpRate(1, -DRIFT_THRESHOLD_SEC)).toBeNull();
    });

    it('holds the current rate past the catch-up band', () => {
        expect(catchUpRate(1, -5)).toBeNull();
        expect(catchUpRate(1, -(CATCH_UP_MAX_SEC + 0.01))).toBeNull();
    });

    it('never speeds up while ahead', () => {
        expect(catchUpRate(1, 1.5)).toBeNull();
        expect(catchUpRate(1, DRIFT_THRESHOLD_SEC + 0.01)).toBeNull();
    });

    it('boosts the room rate while behind inside the band', () => {
        expect(catchUpRate(1, -1.5)).toBe(1.4);
        expect(catchUpRate(1, -CATCH_UP_MAX_SEC)).toBe(1.4);
    });

    it('caps the boost at the schema maximum', () => {
        expect(catchUpRate(2.5, -2)).toBe(3);
        expect(catchUpRate(1, -2)).toBe(1.4);
    });
});

describe('isRemoteSeekActive', () => {
    const preview = { active: true, userId: 'other', targetMs: 9000, updatedAt: 1000 };

    it('is false without a preview or an inactive one', () => {
        expect(isRemoteSeekActive(null, 'self', 2000)).toBe(false);
        expect(isRemoteSeekActive({ ...preview, active: false }, 'self', 2000)).toBe(false);
    });

    it('ignores our own preview', () => {
        expect(isRemoteSeekActive({ ...preview, userId: 'self' }, 'self', 1500)).toBe(false);
        expect(isRemoteSeekActive({ ...preview, userId: 'self' }, null, 1500)).toBe(true);
    });

    it('is true while another user scrub is fresh', () => {
        expect(isRemoteSeekActive(preview, 'self', 2000)).toBe(true);
        expect(isRemoteSeekActive(preview, 'self', 3500)).toBe(true);
    });

    it('goes stale after the window', () => {
        expect(isRemoteSeekActive(preview, 'self', 3600)).toBe(false);
        expect(isRemoteSeekActive(preview, 'self', 99_999)).toBe(false);
    });

    it('treats a preview without a usable timestamp as active', () => {
        expect(isRemoteSeekActive({ ...preview, updatedAt: 0 }, 'self', 99_999)).toBe(true);
        expect(isRemoteSeekActive({ ...preview, updatedAt: Number.NaN }, 'self', 99_999)).toBe(
            true,
        );
    });
});

describe('catch-up clear threshold', () => {
    it('documents the restore band used by the sync decision', () => {
        expect(CATCH_UP_CLEAR_SEC).toBeLessThan(DRIFT_THRESHOLD_SEC);
        expect(CATCH_UP_CLEAR_SEC).toBeGreaterThan(0);
    });
});
