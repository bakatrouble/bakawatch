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
    const { payload } = message;
    if (!isRecord(payload)) {
        return message;
    }
    const flat: Record<string, unknown> = { ...message };
    delete flat.payload;
    const candidates = collectCandidates(payload, flat);
    mergeFlat(flat, payload, candidates);
    return flat as WireMessage;
}

function mergeFlat(
    flat: Record<string, unknown>,
    payload: Record<string, unknown>,
    candidates: Record<string, unknown>[],
): void {
    mergeCandidates(flat, candidates);
    mergePayloadFields(flat, payload);
    mergeSecurity(flat, payload);
    mergeOutcome(flat, payload);
}

function hoistAnchor(flat: Record<string, unknown>, playback: Record<string, unknown>): void {
    const anchor = playback.timelineAnchorMs;
    if (
        flat.positionMs === undefined &&
        flat.positionSec === undefined &&
        typeof anchor === 'number'
    ) {
        flat.positionMs = anchor;
    }
}

function collectPositionCandidates(
    payload: Record<string, unknown>,
    flat: Record<string, unknown>,
    candidates: Record<string, unknown>[],
): void {
    const { position } = payload;
    if (!isRecord(position)) {
        return;
    }
    candidates.push(position);
    const { playback } = position;
    if (isRecord(playback)) {
        candidates.push(playback);
        hoistAnchor(flat, playback);
    }
}

function collectStateCandidates(
    payload: Record<string, unknown>,
    flat: Record<string, unknown>,
    candidates: Record<string, unknown>[],
): void {
    const { state } = payload;
    if (!isRecord(state)) {
        return;
    }
    collectStatePosition(state, flat, candidates);
    hoistStateFields(state, flat);
}

function collectStatePosition(
    state: Record<string, unknown>,
    flat: Record<string, unknown>,
    candidates: Record<string, unknown>[],
): void {
    const statePosition = state.position;
    if (!isRecord(statePosition)) {
        return;
    }
    candidates.push(statePosition);
    const { playback } = statePosition;
    if (isRecord(playback)) {
        candidates.push(playback);
        hoistAnchor(flat, playback);
    }
}

function hoistStateFields(state: Record<string, unknown>, flat: Record<string, unknown>): void {
    if (typeof state.revision === 'number' && flat.revision === undefined) {
        flat.revision = state.revision;
    }
    if (typeof state.instanceId === 'string' && flat.instanceId === undefined) {
        flat.instanceId = state.instanceId;
    }
    if (Array.isArray(state.playlist) && flat.playlist === undefined) {
        flat.playlist = state.playlist;
    }
}

function collectPlaybackCandidate(
    payload: Record<string, unknown>,
    flat: Record<string, unknown>,
    candidates: Record<string, unknown>[],
): void {
    const nested = payload.playback;
    if (!isRecord(nested)) {
        return;
    }
    candidates.push(nested);
    hoistAnchor(flat, nested);
}

function collectCandidates(
    payload: Record<string, unknown>,
    flat: Record<string, unknown>,
): Record<string, unknown>[] {
    const candidates: Record<string, unknown>[] = [];
    collectPositionCandidates(payload, flat, candidates);
    collectStateCandidates(payload, flat, candidates);
    collectPlaybackCandidate(payload, flat, candidates);
    return candidates;
}

function mergeCandidates(
    flat: Record<string, unknown>,
    candidates: Record<string, unknown>[],
): void {
    for (const record of candidates) {
        for (const [key, value] of Object.entries(record)) {
            if (!(key in flat)) {
                flat[key] = value;
            }
        }
    }
}

function mergePayloadFields(flat: Record<string, unknown>, payload: Record<string, unknown>): void {
    for (const [key, value] of Object.entries(payload)) {
        if (key !== 'playback' && key !== 'position' && key !== 'state' && !(key in flat)) {
            flat[key] = value;
        }
    }
}

// Admission `security` and import `outcome` stay nested for their
// dedicated readers, but hoist a copy flat too so old readers keep
// working during the rollout.
function mergeSecurity(flat: Record<string, unknown>, payload: Record<string, unknown>): void {
    const { security } = payload;
    if (!isRecord(security)) {
        return;
    }
    for (const [key, value] of Object.entries(security)) {
        if (!(key in flat)) {
            flat[key] = value;
        }
    }
    if (flat.security === undefined) {
        flat.security = security;
    }
}

function mergeOutcome(flat: Record<string, unknown>, payload: Record<string, unknown>): void {
    const { outcome } = payload;
    if (isRecord(outcome) && flat.outcome === undefined) {
        flat.outcome = outcome;
    }
}

// Narrow known frames to the generated union; all other S2C frames pass through structurally.
export function asKnownMessage(message: WireMessage): ServerMessage | WireMessage {
    switch (message.type) {
        case 'room:join':
        case 'room:snapshot':
        case 'presence:batch':
        case 'room:error': {
            return message as unknown as ServerMessage;
        }
        default: {
            return message;
        }
    }
}
