// GET /api/me/rooms: the rooms the logged-in account owns, with row validation. Plain fetch,
// so every failure is logged through `logApiFailure` here.

import { logApiFailure } from '@bakawatch/shared/telemetry/events.ts';

import { ApiError } from '../types';
import { API_BASE, networkError } from './shared';

// GET /api/me/rooms row: every room the logged-in account owns, newest
// first, at most 200.
interface MyRoomCurrentItem {
    // Item name, or the source URL when the item has no name.
    name: string;
    // Server thumbnail, null when the item has none yet.
    thumbnailUrl?: string | null;
}

export interface MyRoomRow {
    roomId: string;
    // Optional display name (null when unset); the header helper
    // falls back to the slug.
    displayName?: string | null;
    createdAt: string;
    hasPassword: boolean;
    defaultJoinRole: string;
    // Custom-slug rooms are permanent; random-slug rooms without it
    // are temporary and cleaned up after 24 h empty.
    permanent: boolean;
    // The current playlist item, null when nothing is queued.
    currentItem: MyRoomCurrentItem | null;
    // Joined viewers, from the live room state.
    viewerCount: number;
}

// GET /api/me/rooms through plain fetch, which keeps the row validation here
// and logs every failure through `logApiFailure`; the generated SDK also has
// this operation. Session cookie authenticates the call;
// 401 means nobody is logged in.
export async function listMyRooms(): Promise<MyRoomRow[]> {
    const startedAt = Date.now();
    const response = await fetchRoomsResponse(startedAt);
    checkRoomsResponse(response, startedAt);
    const rooms = roomsFieldOf(await readRoomsJson(response));
    if (!Array.isArray(rooms)) {
        throw new ApiError('rooms-failed', 'Could not load rooms.');
    }
    return rooms.filter(isMyRoomRow).slice(0, 200);
}

async function fetchRoomsResponse(startedAt: number): Promise<Response> {
    try {
        return await fetch(`${API_BASE}/api/me/rooms`, { credentials: 'same-origin' });
    } catch {
        logApiFailure('GET', '/api/me/rooms', 0, Date.now() - startedAt);
        throw networkError();
    }
}

function checkRoomsResponse(response: Response, startedAt: number): void {
    if (response.status === 401) {
        logApiFailure('GET', '/api/me/rooms', 401, Date.now() - startedAt);
        throw new ApiError('not-logged-in', 'Log in to see your rooms.');
    }
    if (!response.ok) {
        logApiFailure('GET', '/api/me/rooms', response.status, Date.now() - startedAt);
        throw new ApiError('rooms-failed', `Could not load rooms (HTTP ${response.status}).`);
    }
}

async function readRoomsJson(response: Response): Promise<unknown> {
    try {
        return await response.json();
    } catch {
        throw new ApiError('rooms-failed', 'Could not load rooms.');
    }
}

function roomsFieldOf(body: unknown): unknown {
    if (typeof body === 'object' && body !== null && 'rooms' in body) {
        return (body as { rooms: unknown }).rooms;
    }
    return undefined;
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
    const { displayName } = row as { displayName?: unknown };
    const { permanent } = row as { permanent?: unknown };
    const { viewerCount } = row as { viewerCount?: unknown };
    const { currentItem } = row as { currentItem?: unknown };
    return (
        'createdAt' in row &&
        typeof (row as { createdAt: unknown }).createdAt === 'string' &&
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
    const { thumbnailUrl } = record;
    return thumbnailUrl === undefined || thumbnailUrl === null || typeof thumbnailUrl === 'string';
}
