// Ordering guard for room:control frames and room snapshots. The server bumps
// `revision` (and `generation` on playback changes) on every change
// to a room record, and stamps every frame with the record's `createdAt`.
// Nodes do not share an ordering, so a frame older than what this client
// already applied can only be late (another node, a throttled tab, a stale
// echo). Such a frame must not regress the room.
//
// `createdAt` names the room instance: a room deleted and recreated under the
// same slug starts again at revision 1, so a frame with a later `createdAt`
// replaces the clock instead of being compared against the old instance. A
// frame with an earlier `createdAt` belongs to a deleted instance and is stale.

import type { WireMessage } from '../realtime/ws';

export interface ControlClock {
    // Creation time (ms) of the room record the clock belongs to; null until
    // a frame carries one.
    createdAt: number | null;
    // Highest room generation applied; null until one is seen.
    generation: number | null;
    // Highest revision applied; null until one is seen.
    revision: number | null;
}

export function emptyControlClock(): ControlClock {
    return { createdAt: null, generation: null, revision: null };
}

type Counter = 'createdAt' | 'generation' | 'revision';

function field(frame: WireMessage, key: Counter): number | null {
    const value = frame[key];
    return typeof value === 'number' ? value : null;
}

// True when the frame's room instance is newer than the clock's.
function isNewerInstance(clock: ControlClock, createdAt: number | null): boolean {
    return createdAt !== null && (clock.createdAt === null || createdAt > clock.createdAt);
}

// True when the frame is older than the clock: from an earlier room instance,
// or from the same instance with a lower generation or revision.
export function isStaleControl(clock: ControlClock, frame: WireMessage): boolean {
    const createdAt = field(frame, 'createdAt');
    if (createdAt !== null && clock.createdAt !== null && createdAt < clock.createdAt) {
        return true;
    }
    if (isNewerInstance(clock, createdAt)) {
        return false;
    }
    const generation = field(frame, 'generation');
    const revision = field(frame, 'revision');
    return (
        (generation !== null && clock.generation !== null && generation < clock.generation) ||
        (revision !== null && clock.revision !== null && revision < clock.revision)
    );
}

// Advances the clock with a frame that was not stale. A newer room instance
// replaces the clock; within one instance the counters only move forward.
export function advanceControlClock(clock: ControlClock, frame: WireMessage): ControlClock {
    const createdAt = field(frame, 'createdAt');
    const generation = field(frame, 'generation');
    const revision = field(frame, 'revision');
    if (isNewerInstance(clock, createdAt)) {
        return { createdAt, generation, revision: revision };
    }
    return {
        createdAt: clock.createdAt ?? createdAt,
        generation: pick(clock.generation, generation),
        revision: pick(clock.revision, revision),
    };
}

function pick(current: number | null, next: number | null): number | null {
    if (next === null) {
        return current;
    }
    if (current === null) {
        return next;
    }
    return Math.max(current, next);
}
