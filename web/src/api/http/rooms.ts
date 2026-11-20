// DELETE /api/rooms/{id} (src/routes/rooms.rs, PLAN §2.10) through the
// generated SDK.

import { logApiFailure } from '../../telemetry/events';
import { deleteRoomHandler as deleteRoomHandlerSdk } from '../generated';
import { ApiError } from '../types';
import { API_BASE, errorMessage, networkError } from './shared';

// GET /api/me/rooms row: every room the logged-in account owns, newest
// first, at most 200.
export interface MyRoomCurrentItem {
    // Item name, or the source URL when the item has no name.
    name: string;
    // Server thumbnail, null when the item has none yet.
    thumbnailUrl?: string | null;
}

export interface MyRoomRow {
    roomId: string;
    // SYNC-150: optional display name (null when unset); the header helper
    // falls back to the slug.
    displayName?: string | null;
    createdAt: number;
    hasPassword: boolean;
    defaultJoinRole: string;
    // SYNC-160: custom-slug rooms are permanent; random-slug rooms without it
    // are temporary and cleaned up after 24 h empty.
    permanent: boolean;
    // SYNC-167: the current playlist item, null when nothing is queued.
    currentItem: MyRoomCurrentItem | null;
    // SYNC-167: joined viewers, from the live room state.
    viewerCount: number;
}

// GET /api/me/rooms through plain fetch: the generated client has no
// operation for this route yet. Session cookie authenticates the call;
// 401 means nobody is logged in.
export async function listMyRooms(): Promise<MyRoomRow[]> {
    const startedAt = Date.now();
    let response: Response;
    try {
        response = await fetch(`${API_BASE}/api/me/rooms`, { credentials: 'same-origin' });
    } catch {
        logApiFailure('GET', '/api/me/rooms', 0, Date.now() - startedAt);
        throw networkError();
    }
    if (response.status === 401) {
        logApiFailure('GET', '/api/me/rooms', 401, Date.now() - startedAt);
        throw new ApiError('not-logged-in', 'Log in to see your rooms.');
    }
    if (!response.ok) {
        logApiFailure('GET', '/api/me/rooms', response.status, Date.now() - startedAt);
        throw new ApiError('rooms-failed', `Could not load rooms (HTTP ${response.status}).`);
    }
    let body: unknown;
    try {
        body = await response.json();
    } catch {
        throw new ApiError('rooms-failed', 'Could not load rooms.');
    }
    const rooms =
        typeof body === 'object' && body !== null && 'rooms' in body
            ? (body as { rooms: unknown }).rooms
            : undefined;
    if (!Array.isArray(rooms)) {
        throw new ApiError('rooms-failed', 'Could not load rooms.');
    }
    return rooms.filter(isMyRoomRow).slice(0, 200);
}

function isMyRoomRow(row: unknown): row is MyRoomRow {
    if (
        typeof row !== 'object' ||
        row === null ||
        !('roomId' in row) ||
        typeof (row as { roomId: unknown }).roomId !== 'string'
    ) {
        return false;
    }
    const displayName = (row as { displayName?: unknown }).displayName;
    const permanent = (row as { permanent?: unknown }).permanent;
    const viewerCount = (row as { viewerCount?: unknown }).viewerCount;
    const currentItem = (row as { currentItem?: unknown }).currentItem;
    return (
        'createdAt' in row &&
        typeof (row as { createdAt: unknown }).createdAt === 'number' &&
        'hasPassword' in row &&
        typeof (row as { hasPassword: unknown }).hasPassword === 'boolean' &&
        'defaultJoinRole' in row &&
        typeof (row as { defaultJoinRole: unknown }).defaultJoinRole === 'string' &&
        'permanent' in row &&
        typeof permanent === 'boolean' &&
        (displayName === undefined || displayName === null || typeof displayName === 'string') &&
        'viewerCount' in row &&
        typeof viewerCount === 'number' &&
        Number.isFinite(viewerCount) &&
        'currentItem' in row &&
        (currentItem === null || isMyRoomCurrentItem(currentItem))
    );
}

function isMyRoomCurrentItem(item: unknown): item is MyRoomCurrentItem {
    if (typeof item !== 'object' || item === null) {
        return false;
    }
    const record = item as { name?: unknown; thumbnailUrl?: unknown };
    if (typeof record.name !== 'string') {
        return false;
    }
    const thumbnailUrl = record.thumbnailUrl;
    return thumbnailUrl === undefined || thumbnailUrl === null || typeof thumbnailUrl === 'string';
}

// DELETE /api/rooms/{id}: body `{confirm: "<slug>"}` matches the room slug
// exactly. Logged-in callers authenticate with the session cookie; the
// anonymous `userId + userSecret` pair is not sent yet because the web app
// has no anonymous-identity storage (add it to the body when that lands).
export async function deleteRoom(id: string, confirm: string): Promise<void> {
    const startedAt = Date.now();
    const result = await deleteRoomHandlerSdk({ path: { id }, body: { confirm } });
    if (result.error === undefined && result.data !== undefined) {
        return;
    }
    if (result.response === undefined) {
        logApiFailure('DELETE', '/api/rooms/{id}', 0, Date.now() - startedAt);
        throw networkError();
    }
    const status = result.response.status;
    logApiFailure('DELETE', '/api/rooms/{id}', status, Date.now() - startedAt);
    const body = result.error;
    const code =
        typeof body === 'object' && body !== null && 'error' in body
            ? String((body as { error: unknown }).error)
            : '';
    if (status === 400 && code === 'confirm_mismatch') {
        throw new ApiError('confirm-mismatch', 'Confirmation does not match the room slug.');
    }
    if (status === 401) {
        throw new ApiError('not-logged-in', 'Log in to delete this room.');
    }
    if (status === 403) {
        throw new ApiError('not-allowed', 'You are not allowed to delete this room.');
    }
    if (status === 404) {
        throw new ApiError('not-found', 'Room not found.');
    }
    throw new ApiError('delete-failed', errorMessage(body, `Delete failed (HTTP ${status}).`));
}
