// Serving the local-file share's reads: the server asks for a byte range of
// a shared File (local-media:read); these helpers decide what to answer and
// slice the bytes. The socket send stays in useLocalShare.

import type { WireMessage } from '@bakawatch/api/realtime/ws.ts';
import { guardedAsync } from '@bakawatch/shared/utils/guard.ts';

import { getSharedLocalFile } from './localMediaFiles';
import { unwrapPayload } from './usePlaylist';

// binary fast path: u32 BE id-len || requestId UTF-8 || raw bytes.
// Errors have no binary form (JSON {requestId, error} instead).
export function encodeChunkFrame(
    requestId: string,
    bytes: Uint8Array<ArrayBufferLike>,
): Uint8Array<ArrayBuffer> {
    const id = new TextEncoder().encode(requestId);
    const frame = new Uint8Array(4 + id.length + bytes.length);
    new DataView(frame.buffer).setUint32(0, id.length);
    frame.set(id, 4);
    frame.set(bytes, 4 + id.length);
    return frame;
}

export function bytesToBase64(bytes: Uint8Array): string {
    let binary = '';
    const CHUNK = 0x80_00;
    for (let offset = 0; offset < bytes.length; offset += CHUNK) {
        binary += String.fromCharCode(...bytes.subarray(offset, offset + CHUNK));
    }
    return btoa(binary);
}

type OwnReadFrame = WireMessage & { requestId: string; localMediaId: string };

export interface ReadPlan {
    requestId: string;
    localMediaId: string;
    file: File;
    from: number;
    to: number;
}

export type ReadResolution =
    | { kind: 'ignore' }
    | { error: string; kind: 'error'; requestId: string }
    | { kind: 'chunk'; plan: ReadPlan };

function isOwnReadFrame(frame: WireMessage, selfUid: string | null): frame is OwnReadFrame {
    return (
        frame.type === 'local-media:read' &&
        selfUid !== null &&
        frame.targetUserId === selfUid &&
        typeof frame.requestId === 'string' &&
        frame.requestId.length > 0 &&
        typeof frame.localMediaId === 'string' &&
        frame.localMediaId.length > 0
    );
}

function readRange(
    start: unknown,
    end: unknown,
    size: number,
): { from: number; to: number } | null {
    if (
        typeof start !== 'number' ||
        typeof end !== 'number' ||
        !Number.isFinite(start) ||
        !Number.isFinite(end) ||
        start < 0 ||
        end < start ||
        start >= size
    ) {
        return null;
    }
    return { from: Math.floor(start), to: Math.min(Math.floor(end), size - 1) };
}

// Null when the slice cannot be read; the caller answers read_failed.
export async function readFileBytes(
    file: File,
    from: number,
    to: number,
): Promise<Uint8Array | null> {
    return guardedAsync(
        async () => new Uint8Array(await file.slice(from, to + 1).arrayBuffer()),
        (error) => {
            console.error(`[bakawatch] local share: could not read bytes ${from}-${to}`, error);
            return null;
        },
    );
}

// The server addresses a read to the media owner only; a frame for another
// user is not ours to answer and resolves to 'ignore'.
export function resolveRead(message: WireMessage, selfUid: string | null): ReadResolution {
    const frame = unwrapPayload(message);
    if (!isOwnReadFrame(frame, selfUid)) {
        return { kind: 'ignore' };
    }
    const file = getSharedLocalFile(frame.localMediaId);
    if (!file) {
        return { error: 'provider_unavailable', kind: 'error', requestId: frame.requestId };
    }
    const range = readRange(frame.start, frame.end, file.size);
    if (!range) {
        return { error: 'invalid_range', kind: 'error', requestId: frame.requestId };
    }
    return {
        kind: 'chunk',
        plan: {
            file,
            from: range.from,
            localMediaId: frame.localMediaId,
            requestId: frame.requestId,
            to: range.to,
        },
    };
}
