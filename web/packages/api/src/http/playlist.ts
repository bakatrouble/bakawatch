// Playlist mutations over REST (moved off the socket).
//
// Every call attaches the stored anonymous pair when one exists (the same
// pair room:join uses); logged-in callers authenticate with the session
// cookie and omit it. The server answers with the updated playlist state
// (the created item for adds, the per-entry outcome for imports) and fans
// out room:snapshot to the room's sockets, so callers do not apply the
// answer locally — the snapshot subscription stays the source of truth.

import { logApiFailure } from '@bakawatch/shared/telemetry/events.ts';

import {
    addLocalHandler as addLocalHandlerSdk,
    addUrlHandler as addUrlHandlerSdk,
    importHandler as importHandlerSdk,
    moveHandler as moveHandlerSdk,
    removeHandler as removeHandlerSdk,
    retryHandler as retryHandlerSdk,
} from '../generated';
import type {
    ImportResponse,
    PlaylistItem as PlaylistItemDto,
    PlaylistStateResponse,
} from '../generated/types.gen.ts';
import { readAnonymousIdentity } from '../realtime/ws';
import { ApiError } from '../types';
import { PROBLEM_TYPE, isMalformedBody, problemFrom, problemText } from './problem';
import { networkError } from './shared';

interface SdkResult<T> {
    data?: T;
    error?: unknown;
    response?: Response;
    request?: Request;
}

interface PlaylistCallContext {
    action: string;
    method: string;
    path: string;
    startedAt: number;
    url?: string;
}

function identityFields(): { identity?: { userId?: string; userSecret?: string } } {
    const pair = readAnonymousIdentity();
    return pair ? { identity: { userId: pair.uid, userSecret: pair.secret } } : {};
}

// Host of the submitted URL for display; the raw text when it does not parse.
function hostOf(url: string): string {
    try {
        return new URL(url).hostname;
    } catch {
        return url;
    }
}

// User sentence for a refused SSRF add. The server's detail names the rule
// ("blocked IP address: ..." or "blocked hostname: ..."); the host shown is
// the one the user typed.
function ssrfText(detail: string | undefined, url: string): string {
    const host = hostOf(url);
    if (detail?.startsWith('blocked IP address') === true) {
        return `This address (${host}) is on a private network and is not allowed on this server.`;
    }
    if (detail?.startsWith('blocked hostname') === true) {
        return `This host (${host}) is not allowed on this server.`;
    }
    return detail ?? 'This URL is not allowed on this server.';
}

// 'not-found' text for a missing item or preview.
function missingPlaylistText(problem: ReturnType<typeof problemFrom>): string {
    const missing = problem.code === 'item_not_found' || problem.code === 'preview_not_found';
    return missing ? 'The playlist item was not found.' : 'Room not found.';
}

// Conflict and bad-request errors that carry a problem type.
function problemTypeError(
    status: number,
    problem: ReturnType<typeof problemFrom>,
    context: PlaylistCallContext,
): ApiError | null {
    if (status === 409 && problem.type === PROBLEM_TYPE.playlistLimit) {
        return new ApiError('playlist-full', 'The playlist is full.');
    }
    if (status === 400 && problem.type === PROBLEM_TYPE.ssrfBlocked) {
        return new ApiError('ssrf-blocked', ssrfText(problem.detail, context.url ?? ''));
    }
    if (status === 409 && problem.type === PROBLEM_TYPE.playlistPreviewRequired) {
        return new ApiError(
            'playlist-preview-required',
            'This link names a series or season. Its episodes import as a playlist preview.',
        );
    }
    if (isMalformedBody(status, problem)) {
        return new ApiError(
            'playlist-malformed',
            `${context.action}: the server did not accept the request.`,
        );
    }
    return null;
}

function playlistErrorFor(
    status: number,
    problem: ReturnType<typeof problemFrom>,
    context: PlaylistCallContext,
): ApiError | null {
    if (status === 403) {
        return new ApiError('not-allowed', 'You are not allowed to change the playlist.');
    }
    if (status === 404) {
        return new ApiError('not-found', missingPlaylistText(problem));
    }
    return problemTypeError(status, problem, context);
}

function throwPlaylistError(
    result: { response?: Response; error?: unknown },
    context: PlaylistCallContext,
): never {
    const { method, path, startedAt, action } = context;
    if (result.response === undefined) {
        logApiFailure(method, path, 0, Date.now() - startedAt);
        throw networkError();
    }
    const { status } = result.response;
    logApiFailure(method, path, status, Date.now() - startedAt);
    const problem = problemFrom(result.response, result.error);
    throw (
        playlistErrorFor(status, problem, context) ??
        new ApiError('playlist-failed', problemText(problem, `${action} (HTTP ${status}).`))
    );
}

function unwrap<T>(context: PlaylistCallContext & { result: SdkResult<T> }): T {
    const { result } = context;
    if (result.error === undefined && result.data !== undefined) {
        return result.data;
    }
    throwPlaylistError(result, context);
}

export async function addPlaylistUrl(roomId: string, url: string): Promise<PlaylistItemDto> {
    const startedAt = Date.now();
    return unwrap({
        action: 'Queue failed',
        method: 'POST',
        path: '/api/rooms/{id}/playlist/items',
        result: await addUrlHandlerSdk({
            body: { url, ...identityFields() },
            path: { id: roomId },
        }),
        startedAt,
        url,
    });
}

export async function addPlaylistLocal(
    roomId: string,
    local: {
        localMediaId: string;
        name: string;
        mimeType: string;
        sizeBytes: number;
        durationSeconds?: number;
    },
): Promise<PlaylistItemDto> {
    const startedAt = Date.now();
    return unwrap({
        action: 'Queue failed',
        method: 'POST',
        path: '/api/rooms/{id}/playlist/items/local',
        result: await addLocalHandlerSdk({
            body: { ...local, ...identityFields() },
            path: { id: roomId },
        }),
        startedAt,
    });
}

export async function removePlaylistItem(
    roomId: string,
    itemId: string,
): Promise<PlaylistStateResponse> {
    const startedAt = Date.now();
    return unwrap({
        action: 'Remove failed',
        method: 'DELETE',
        path: '/api/rooms/{id}/playlist/items/{itemId}',
        result: await removeHandlerSdk({
            body: { ...identityFields() },
            path: { id: roomId, itemId },
        }),
        startedAt,
    });
}

export async function retryPlaylistItem(
    roomId: string,
    itemId: string,
): Promise<PlaylistStateResponse> {
    const startedAt = Date.now();
    return unwrap({
        action: 'Retry failed',
        method: 'POST',
        path: '/api/rooms/{id}/playlist/items/{itemId}/retry',
        result: await retryHandlerSdk({
            body: { ...identityFields() },
            path: { id: roomId, itemId },
        }),
        startedAt,
    });
}

export async function movePlaylistItem(
    roomId: string,
    itemId: string,
    toIndex: number,
): Promise<PlaylistStateResponse> {
    const startedAt = Date.now();
    return unwrap({
        action: 'Move failed',
        method: 'POST',
        path: '/api/rooms/{id}/playlist/items/{itemId}/move',
        result: await moveHandlerSdk({
            body: { toIndex, ...identityFields() },
            path: { id: roomId, itemId },
        }),
        startedAt,
    });
}

export async function importPlaylist(
    roomId: string,
    previewId: string,
    entryIds: string[],
): Promise<ImportResponse> {
    const startedAt = Date.now();
    return unwrap({
        action: 'Import failed',
        method: 'POST',
        path: '/api/rooms/{id}/playlist/import',
        result: await importHandlerSdk({
            body: { entryIds, previewId, ...identityFields() },
            path: { id: roomId },
        }),
        startedAt,
    });
}
