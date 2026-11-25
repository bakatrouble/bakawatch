// Ordering guard for room:control frames. The server bumps `generation` and
// `structuralRevision` on every change, so a frame older than what is already
// applied can only be late (a throttled tab, a stale echo). Such a frame must
// not regress playback.

import type { WireMessage } from '../realtime/ws';

export interface ControlClock {
    // Highest room generation applied; null until the first baseline.
    generation: number | null;
    // Highest structural revision applied; null until one is seen.
    structuralRevision: number | null;
}

export function emptyControlClock(): ControlClock {
    return { generation: null, structuralRevision: null };
}

function field(frame: WireMessage, key: 'generation' | 'structuralRevision'): number | null {
    const value = frame[key];
    return typeof value === 'number' ? value : null;
}

// True when the frame is older than the clock on either counter it carries.
export function isStaleControl(clock: ControlClock, frame: WireMessage): boolean {
    const generation = field(frame, 'generation');
    const structural = field(frame, 'structuralRevision');
    return (
        (generation !== null && clock.generation !== null && generation < clock.generation) ||
        (structural !== null &&
            clock.structuralRevision !== null &&
            structural < clock.structuralRevision)
    );
}

// Advances the clock with the frame's counters. A baseline (the join
// snapshot, the full state) replaces the clock; any other frame only moves
// it forward.
export function advanceControlClock(
    clock: ControlClock,
    frame: WireMessage,
    baseline: boolean,
): ControlClock {
    const generation = field(frame, 'generation');
    const structural = field(frame, 'structuralRevision');
    return {
        generation: pick(clock.generation, generation, baseline),
        structuralRevision: pick(clock.structuralRevision, structural, baseline),
    };
}

function pick(current: number | null, next: number | null, baseline: boolean): number | null {
    if (next === null) {
        return current;
    }
    if (baseline || current === null) {
        return next;
    }
    return Math.max(current, next);
}
