// Ordering guard for room:control frames and room snapshots.
//
// A frame names the room instance it belongs to (`instanceId`, a uuid set when
// the room is created and kept across renames), the live `revision` (moved by
// every commit), and for playback frames the room `generation`. Nodes do not
// share an ordering: within one instance a frame older than what this client
// already applied can only be late (another node, a throttled tab, a stale
// echo), so it must not regress the room.
//
// The instance changes only through a join reply: the server's answer to this
// socket's own join (the first room:snapshot after each connect). A broadcast
// frame of another instance is dropped, so a late frame of a deleted instance
// cannot move the page back to it, and a broadcast cannot introduce a new
// instance either. A join reply of another instance replaces the clock: the
// page follows the room that exists now. Before the first join reply the clock
// holds no instance, and every broadcast frame is dropped.

import type { WireMessage } from '@bakawatch/api/realtime/ws.ts';

export interface ControlClock {
    // The room instance the clock belongs to; null until a join reply sets it.
    instanceId: string | null;
    // Highest room generation applied within the instance; null until one is seen.
    generation: number | null;
    // Highest live revision applied within the instance; null until one is seen.
    revision: number | null;
}

export function emptyControlClock(): ControlClock {
    return { generation: null, instanceId: null, revision: null };
}

type Counter = 'generation' | 'revision';

function counter(frame: WireMessage, key: Counter): number | null {
    const value = frame[key];
    return typeof value === 'number' ? value : null;
}

function instanceOf(frame: WireMessage): string | null {
    const value = frame.instanceId;
    return typeof value === 'string' && value !== '' ? value : null;
}

// True when a broadcast frame must not be applied: no instance is adopted yet,
// the frame belongs to another instance, or it is older than the clock within
// the clock's instance.
export function isStaleControl(clock: ControlClock, frame: WireMessage): boolean {
    if (clock.instanceId === null) {
        return true;
    }
    const instance = instanceOf(frame);
    if (instance !== null && instance !== clock.instanceId) {
        return true;
    }
    const generation = counter(frame, 'generation');
    const revision = counter(frame, 'revision');
    return (
        (generation !== null && clock.generation !== null && generation < clock.generation) ||
        (revision !== null && clock.revision !== null && revision < clock.revision)
    );
}

// Advances the clock with a frame that passed `isStaleControl`: the counters
// only move forward within the instance.
export function advanceControlClock(clock: ControlClock, frame: WireMessage): ControlClock {
    return {
        generation: pick(clock.generation, counter(frame, 'generation')),
        instanceId: clock.instanceId,
        revision: pick(clock.revision, counter(frame, 'revision')),
    };
}

// Applies a join reply. Another instance replaces the clock; the same instance
// is checked like any frame. Returns null when the reply is stale.
export function acceptJoinReply(clock: ControlClock, frame: WireMessage): ControlClock | null {
    const instance = instanceOf(frame);
    if (instance !== null && instance !== clock.instanceId) {
        return {
            generation: counter(frame, 'generation'),
            instanceId: instance,
            revision: counter(frame, 'revision'),
        };
    }
    if (isStaleControl(clock, frame)) {
        return null;
    }
    return advanceControlClock(clock, frame);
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
