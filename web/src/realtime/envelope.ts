// Flat-envelope helpers for the room socket: the request id, the hoisting of
// S2C fields out of the generated `payload` shapes, and the narrowing of known
// frames to the generated union. RoomSocket owns transport and dispatch; the
// frame shapes live here.

import type { ServerMessage } from './generated/client';
import type { WireMessage } from './ws';

export function newRequestId(): string {
    return crypto.randomUUID();
}

function isRecord(value: unknown): value is Record<string, unknown> {
    return typeof value === 'object' && value !== null && !Array.isArray(value);
}

// S2C frames nest fields under `payload`; hoist one level here
// (explicit top-level keys win). `room:control` nests the clock under
// `payload.position.playback` (playback-mutation shape) or
// `payload.state.position.playback` (join/ticker shape); hoist that too,
// mapping `timelineAnchorMs` to `positionMs`. Shared views nest one level
// deeper, so hoist `position`, `state`, `security`, and
// `outcome` as well.
export function flattenMessage(message: WireMessage): WireMessage {
    const payload = message.payload;
    if (!isRecord(payload)) {
        return message;
    }
    const flat: Record<string, unknown> = { ...message };
    delete flat.payload;
    const candidates: Record<string, unknown>[] = [];
    const position = payload.position;
    if (isRecord(position)) {
        candidates.push(position);
        const playback = position.playback;
        if (isRecord(playback)) {
            candidates.push(playback);
            const anchor = playback.timelineAnchorMs;
            if (
                flat.positionMs === undefined &&
                flat.positionSec === undefined &&
                typeof anchor === 'number'
            ) {
                flat.positionMs = anchor;
            }
        }
    }
    const state = payload.state;
    if (isRecord(state)) {
        const statePosition = state.position;
        if (isRecord(statePosition)) {
            candidates.push(statePosition);
            const playback = statePosition.playback;
            if (isRecord(playback)) {
                candidates.push(playback);
                const anchor = playback.timelineAnchorMs;
                if (
                    flat.positionMs === undefined &&
                    flat.positionSec === undefined &&
                    typeof anchor === 'number'
                ) {
                    flat.positionMs = anchor;
                }
            }
        }
        if (typeof state.structuralRevision === 'number' && flat.structuralRevision === undefined) {
            flat.structuralRevision = state.structuralRevision;
        }
        if (typeof state.createdAt === 'number' && flat.createdAt === undefined) {
            flat.createdAt = state.createdAt;
        }
        if (Array.isArray(state.playlist) && flat.playlist === undefined) {
            flat.playlist = state.playlist;
        }
    }
    const nested = payload.playback;
    if (isRecord(nested)) {
        candidates.push(nested);
        const anchor = nested.timelineAnchorMs;
        if (
            flat.positionMs === undefined &&
            flat.positionSec === undefined &&
            typeof anchor === 'number'
        ) {
            flat.positionMs = anchor;
        }
    }
    for (const record of candidates) {
        for (const [key, value] of Object.entries(record)) {
            if (!(key in flat)) {
                flat[key] = value;
            }
        }
    }
    for (const [key, value] of Object.entries(payload)) {
        if (key !== 'playback' && key !== 'position' && key !== 'state' && !(key in flat)) {
            flat[key] = value;
        }
    }
    // Admission `security` and import `outcome` stay nested for their
    // dedicated readers, but hoist a copy flat too so old readers keep
    // working during the rollout.
    const security = payload.security;
    if (isRecord(security)) {
        for (const [key, value] of Object.entries(security)) {
            if (!(key in flat)) {
                flat[key] = value;
            }
        }
        if (flat.security === undefined) {
            flat.security = security;
        }
    }
    const outcome = payload.outcome;
    if (isRecord(outcome) && flat.outcome === undefined) {
        flat.outcome = outcome;
    }
    return flat as WireMessage;
}

// Narrow known frames to the generated union; all other S2C frames pass through structurally.
export function asKnownMessage(message: WireMessage): ServerMessage | WireMessage {
    switch (message.type) {
        case 'room:join':
        case 'room:snapshot':
        case 'presence:batch':
        case 'room:error':
            return message as unknown as ServerMessage;
        default:
            return message;
    }
}
