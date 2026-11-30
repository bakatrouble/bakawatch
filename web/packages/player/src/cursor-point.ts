// Shared pointer (`cursor:point`) geometry and timing. Positions travel
// normalized to the picture rect (the letterboxed video inside the stage),
// so every viewer maps the same spot onto their own layout. Pure functions:
// the DOM wiring lives in the player and in useCursorPointer.

// Server TTL for a pointer that is not refreshed (crates/realtime
// CURSOR_POINT_TTL_MS). The marker fades over the last FADE_MS of it.
const CURSOR_POINT_TTL_MS = 3000;
const CURSOR_POINT_FADE_MS = 500;
// Outgoing throttle while the pointer moves, and the refresh while it rests.
export const CURSOR_POINT_SEND_INTERVAL_MS = 50;
export const CURSOR_POINT_HEARTBEAT_MS = 1000;

export interface PictureRect {
    left: number;
    top: number;
    width: number;
    height: number;
}

export interface NormalizedPoint {
    x: number;
    y: number;
}

export interface RemotePointer extends NormalizedPoint {
    userId: string;
    updatedAt: number;
}

/**
 * The picture rect of a `videoWidth` x `videoHeight` picture contained in a
 * `stageWidth` x `stageHeight` box (letterboxed or pillarboxed, centred). An
 * unknown video size (zero or non-finite) fills the whole stage.
 */
export function pictureRect(
    stageWidth: number,
    stageHeight: number,
    videoWidth: number,
    videoHeight: number,
): PictureRect {
    const full = { height: stageHeight, left: 0, top: 0, width: stageWidth };
    if (
        !(stageWidth > 0 && stageHeight > 0) ||
        !(videoWidth > 0 && videoHeight > 0) ||
        !Number.isFinite(videoWidth + videoHeight)
    ) {
        return full;
    }
    const scale = Math.min(stageWidth / videoWidth, stageHeight / videoHeight);
    const width = videoWidth * scale;
    const height = videoHeight * scale;
    return {
        height,
        left: (stageWidth - width) / 2,
        top: (stageHeight - height) / 2,
        width,
    };
}

/**
 * Normalized `0..=1` position of a point given in stage-local pixels, or null
 * when the point lies outside the picture rect.
 */
export function toNormalized(
    localX: number,
    localY: number,
    rect: PictureRect,
): NormalizedPoint | null {
    if (!(rect.width > 0 && rect.height > 0)) {
        return null;
    }
    const x = (localX - rect.left) / rect.width;
    const y = (localY - rect.top) / rect.height;
    if (!(x >= 0 && x <= 1 && y >= 0 && y <= 1)) {
        return null;
    }
    return { x, y };
}

/** Stage-local pixel position of a normalized point inside the picture rect. */
export function fromNormalized(
    point: NormalizedPoint,
    rect: PictureRect,
): { left: number; top: number } {
    return {
        left: rect.left + point.x * rect.width,
        top: rect.top + point.y * rect.height,
    };
}

/**
 * Opacity of a pointer last refreshed at `updatedAt` as of `nowMs`: full
 * until the last FADE_MS before the TTL, then linear to zero at the TTL.
 * A pointer from the future (clock skew) reads as fresh.
 */
export function pointerOpacity(updatedAt: number, nowMs: number): number {
    const age = nowMs - updatedAt;
    if (!Number.isFinite(age) || age <= CURSOR_POINT_TTL_MS - CURSOR_POINT_FADE_MS) {
        return 1;
    }
    if (age >= CURSOR_POINT_TTL_MS) {
        return 0;
    }
    return (CURSOR_POINT_TTL_MS - age) / CURSOR_POINT_FADE_MS;
}

function finiteInUnitRange(value: unknown): value is number {
    return typeof value === 'number' && Number.isFinite(value) && value >= 0 && value <= 1;
}

/**
 * The pointers of a `room:control` frame (`pointers` keyed by user id), with
 * malformed entries dropped. Absent or non-object reads as none.
 */
export function toRemotePointers(raw: unknown): RemotePointer[] {
    if (typeof raw !== 'object' || raw === null || Array.isArray(raw)) {
        return [];
    }
    const out: RemotePointer[] = [];
    for (const [userId, value] of Object.entries(raw as Record<string, unknown>)) {
        const pointer = toRemotePointer(userId, value);
        if (pointer !== null) {
            out.push(pointer);
        }
    }
    return out;
}

function toRemotePointer(userId: string, value: unknown): RemotePointer | null {
    if (typeof value !== 'object' || value === null) {
        return null;
    }
    const entry = value as Record<string, unknown>;
    const { updatedAt } = entry;
    if (
        userId === '' ||
        !finiteInUnitRange(entry.x) ||
        !finiteInUnitRange(entry.y) ||
        typeof updatedAt !== 'number' ||
        !Number.isFinite(updatedAt)
    ) {
        return null;
    }
    return { updatedAt, userId, x: entry.x, y: entry.y };
}
