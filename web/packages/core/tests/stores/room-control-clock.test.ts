import type { WireMessage } from '@bakawatch/api/realtime/ws.ts';
import { describe, expect, it } from 'vitest';

import {
    type ControlClock,
    acceptJoinReply,
    advanceControlClock,
    emptyControlClock,
    isStaleControl,
} from '../../src/stores/control-clock';

const INSTANCE_A = '6f1c2d3e-0000-4000-8000-00000000000a';
const INSTANCE_B = '6f1c2d3e-0000-4000-8000-00000000000b';

// A join or ticker structure frame of one room instance at a revision.
function structure(instanceId: string, revision: number): WireMessage {
    return { instanceId, playlist: [], revision, type: 'room:control' } as WireMessage;
}

// A playback-mutation frame of one room instance at a generation.
function playback(instanceId: string, generation: number): WireMessage {
    return { generation, instanceId, paused: false, type: 'room:control' } as WireMessage;
}

// The room:snapshot that answers a join (or a broadcast snapshot).
function snapshot(instanceId: string, revision: number, generation: number): WireMessage {
    return { generation, instanceId, revision, type: 'room:snapshot' } as WireMessage;
}

// Applies a frame that the guard accepts, the way the store does.
function apply(clock: ControlClock, frame: WireMessage): ControlClock {
    if (isStaleControl(clock, frame)) {
        throw new Error('the guard dropped a frame the test applies');
    }
    return advanceControlClock(clock, frame);
}

// Joins room instance `instanceId`: the join reply is authoritative.
function joined(clock: ControlClock, reply: WireMessage): ControlClock {
    const next = acceptJoinReply(clock, reply);
    if (next === null) {
        throw new Error('the join reply was refused');
    }
    return next;
}

describe('control clock before the join reply', () => {
    it('drops broadcast frames: no instance is adopted yet', () => {
        const clock = emptyControlClock();
        expect(isStaleControl(clock, structure(INSTANCE_A, 1))).toBe(true);
        expect(isStaleControl(clock, playback(INSTANCE_A, 1))).toBe(true);
    });

    it('adopts the instance of the join reply and its counters', () => {
        const clock = joined(emptyControlClock(), snapshot(INSTANCE_A, 5, 2));
        expect(clock).toEqual({ generation: 2, instanceId: INSTANCE_A, revision: 5 });
    });
});

describe('control clock within one instance', () => {
    it('drops a structure frame older than the applied revision', () => {
        const clock = joined(emptyControlClock(), snapshot(INSTANCE_A, 5, 1));
        expect(isStaleControl(clock, structure(INSTANCE_A, 4))).toBe(true);
        expect(isStaleControl(clock, structure(INSTANCE_A, 6))).toBe(false);
    });

    it('never moves the revision back after a newer frame', () => {
        let clock = joined(emptyControlClock(), snapshot(INSTANCE_A, 5, 1));
        clock = apply(clock, structure(INSTANCE_A, 7));
        expect(isStaleControl(clock, structure(INSTANCE_A, 6))).toBe(true);
        expect(clock.revision).toBe(7);
    });

    it('orders playback frames by generation', () => {
        let clock = joined(emptyControlClock(), snapshot(INSTANCE_A, 5, 1));
        clock = apply(clock, playback(INSTANCE_A, 2));
        expect(isStaleControl(clock, playback(INSTANCE_A, 1))).toBe(true);
        expect(clock.generation).toBe(2);
    });

    it('refuses a join reply older than the applied revision of its own instance', () => {
        const clock = joined(emptyControlClock(), snapshot(INSTANCE_A, 9, 1));
        expect(acceptJoinReply(clock, snapshot(INSTANCE_A, 8, 1))).toBeNull();
    });
});

describe('room instance changes', () => {
    it('drops a frame of another instance: it never switches the clock', () => {
        const clock = joined(emptyControlClock(), snapshot(INSTANCE_A, 9, 1));
        expect(isStaleControl(clock, structure(INSTANCE_B, 1))).toBe(true);
        expect(isStaleControl(clock, playback(INSTANCE_B, 99))).toBe(true);
    });

    it('does not flip back when an old instance frame arrives after the new join', () => {
        let clock = joined(emptyControlClock(), snapshot(INSTANCE_A, 9, 1));
        clock = joined(clock, snapshot(INSTANCE_B, 0, 1));
        expect(clock.instanceId).toBe(INSTANCE_B);
        expect(isStaleControl(clock, structure(INSTANCE_A, 10))).toBe(true);
        expect(isStaleControl(clock, playback(INSTANCE_A, 3))).toBe(true);
        expect(clock.instanceId).toBe(INSTANCE_B);
    });

    it('accepts the new instance through its join reply and applies its frames', () => {
        let clock = joined(emptyControlClock(), snapshot(INSTANCE_A, 9, 1));
        clock = joined(clock, snapshot(INSTANCE_B, 0, 1));
        expect(isStaleControl(clock, structure(INSTANCE_B, 1))).toBe(false);
        clock = apply(clock, structure(INSTANCE_B, 1));
        expect(clock).toEqual({ generation: 1, instanceId: INSTANCE_B, revision: 1 });
    });

    it('resets the counters on a new instance, so its low revision is not stale', () => {
        let clock = joined(emptyControlClock(), snapshot(INSTANCE_A, 40, 7));
        clock = joined(clock, snapshot(INSTANCE_B, 0, 1));
        expect(clock.revision).toBe(0);
        expect(clock.generation).toBe(1);
    });
});
