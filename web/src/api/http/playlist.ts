// Playlist mutations over REST (moved off the socket).
//
// Every call attaches the stored anonymous pair when one exists (the same
// pair room:join uses); logged-in callers authenticate with the session
// cookie and omit it. The server answers with the updated playlist state
// (the created item for adds, the per-entry outcome for imports) and fans
// out room:snapshot to the room's sockets, so callers do not apply the
// answer locally — the snapshot subscription stays the source of truth.

import { readAnonymousIdentity } from '../../realtime/ws';
import { logApiFailure } from '../../telemetry/events';
import {
    addLocalHandler as addLocalHandlerSdk,
    addUrlHandler as addUrlHandlerSdk,
    importHandler as importHandlerSdk,
    moveHandler as moveHandlerSdk,
    removeHandler as removeHandlerSdk,
    renameHandler as renameHandlerSdk,
    retryHandler as retryHandlerSdk,
} from '../generated';
import type {
    ImportResponse,
    PlaylistItem as PlaylistItemDto,
    PlaylistStateResponse,
} from '../generated/types.gen';
import { ApiError } from '../types';
import { PROBLEM_TYPE, problemFrom, problemText } from './problem';
import { networkError } from './shared';

type SdkResult<T> = {
    data?: T;
    error?: unknown;
    response?: Response;
    request?: Request;
};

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

function throwPlaylistError(
    method: string,
    path: string,
    startedAt: number,
    result: { response?: Response; error?: unknown },
    action: string,
    url: string,
): never {
    if (result.response === undefined) {
        logApiFailure(method, path, 0, Date.now() - startedAt);
        throw networkError();
    }
    const status = result.response.status;
    logApiFailure(method, path, status, Date.now() - startedAt);
    const problem = problemFrom(result.response, result.error);
    if (status === 403) {
        throw new ApiError('not-allowed', 'You are not allowed to change the playlist.');
    }
    if (status === 404) {
        const missing =
            problem.code === 'item_not_found' || problem.code === 'preview_not_found'
                ? 'The playlist item was not found.'
                : 'Room not found.';
        throw new ApiError('not-found', missing);
    }
    if (status === 409 && problem.type === PROBLEM_TYPE.playlistLimit) {
        throw new ApiError('playlist-full', 'The playlist is full.');
    }
    if (status === 400 && problem.type === PROBLEM_TYPE.ssrfBlocked) {
        throw new ApiError('ssrf-blocked', ssrfText(problem.detail, url));
    }
    if (status === 409 && problem.type === PROBLEM_TYPE.playlistPreviewRequired) {
        throw new ApiError(
            'playlist-preview-required',
            'This link names a series or season. Its episodes import as a playlist preview.',
        );
    }
    throw new ApiError('playlist-failed', problemText(problem, `${action} (HTTP ${status}).`));
}

function unwrap<T>(
    method: string,
    path: string,
    startedAt: number,
    result: SdkResult<T>,
    action: string,
    url = '',
): T {
    if (result.error === undefined && result.data !== undefined) {
        return result.data;
    }
    throwPlaylistError(method, path, startedAt, result, action, url);
}

export async function addPlaylistUrl(roomId: string, url: string): Promise<PlaylistItemDto> {
    const startedAt = Date.now();
    return unwrap(
        'POST',
        '/api/rooms/{id}/playlist/items',
        startedAt,
        await addUrlHandlerSdk({
            path: { id: roomId },
            body: { url, ...identityFields() },
        }),
        'Queue failed',
        url,
    );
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
    return unwrap(
        'POST',
        '/api/rooms/{id}/playlist/items/local',
        startedAt,
        await addLocalHandlerSdk({
            path: { id: roomId },
            body: { ...local, ...identityFields() },
        }),
        'Queue failed',
    );
}

export async function renamePlaylistItem(
    roomId: string,
    itemId: string,
    name: string,
): Promise<PlaylistStateResponse> {
    const startedAt = Date.now();
    return unwrap(
        'PATCH',
        '/api/rooms/{id}/playlist/items/{itemId}',
        startedAt,
        await renameHandlerSdk({
            path: { id: roomId, itemId },
            body: { name, ...identityFields() },
        }),
        'Rename failed',
    );
}

export async function removePlaylistItem(
    roomId: string,
    itemId: string,
): Promise<PlaylistStateResponse> {
    const startedAt = Date.now();
    return unwrap(
        'DELETE',
        '/api/rooms/{id}/playlist/items/{itemId}',
        startedAt,
        await removeHandlerSdk({
            path: { id: roomId, itemId },
            body: { ...identityFields() },
        }),
        'Remove failed',
    );
}

export async function retryPlaylistItem(
    roomId: string,
    itemId: string,
): Promise<PlaylistStateResponse> {
    const startedAt = Date.now();
    return unwrap(
        'POST',
        '/api/rooms/{id}/playlist/items/{itemId}/retry',
        startedAt,
        await retryHandlerSdk({
            path: { id: roomId, itemId },
            body: { ...identityFields() },
        }),
        'Retry failed',
    );
}

export async function movePlaylistItem(
    roomId: string,
    itemId: string,
    toIndex: number,
): Promise<PlaylistStateResponse> {
    const startedAt = Date.now();
    return unwrap(
        'POST',
        '/api/rooms/{id}/playlist/items/{itemId}/move',
        startedAt,
        await moveHandlerSdk({
            path: { id: roomId, itemId },
            body: { toIndex, ...identityFields() },
        }),
        'Move failed',
    );
}

export async function importPlaylist(
    roomId: string,
    previewId: string,
    entryIds: string[],
): Promise<ImportResponse> {
    const startedAt = Date.now();
    return unwrap(
        'POST',
        '/api/rooms/{id}/playlist/import',
        startedAt,
        await importHandlerSdk({
            path: { id: roomId },
            body: { previewId, entryIds, ...identityFields() },
        }),
        'Import failed',
    );
}
