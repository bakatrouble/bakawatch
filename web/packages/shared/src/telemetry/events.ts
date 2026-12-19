// Verbose frontend telemetry: one small helper per key point so
// pages, stores and composables log without touching frame handling. Every
// attribute goes through the redaction helpers via emitTelemetryEvent; room
// ids are sent raw as `room.id` (the slug is also the room's join link),
// item ids stay FNV-1a hashes, times are rounded, and no names, URLs (beyond
// route templates), bodies, tokens or secrets ever leave the browser. Event
// names and attribute keys are kebab-case. Debug-gated events (sync details,
// seek-preview transitions, presence/preference cadence) ship only when
// VITE_TELEMETRY_LEVEL=debug; everything else is info/warn/error.
import { emitTelemetryEvent } from './gate';

/** FNV-1a 32-bit hex: item ids never leave the browser raw. */
function hashId(value: string): string {
    // oxfmt-ignore
    let hash = 0x81_1C_9D_C5;
    for (let index = 0; index < value.length; index += 1) {
        hash ^= value.charCodeAt(index);
        hash = Math.imul(hash, 0x01_00_01_93);
    }
    return (hash >>> 0).toString(16).padStart(8, '0');
}

/** Raw room slug attribute: omitted when the room is unknown. */
function roomAttr(roomId?: string): Record<string, string> {
    return roomId !== undefined && roomId !== '' ? { 'room.id': roomId } : {};
}

// Upper bounds (ms, exclusive) and their bucket labels; the last one wins
// for larger drift.
const DRIFT_BUCKETS: readonly (readonly [number, string])[] = [
    [100, 'under-100ms'],
    [250, '100-250ms'],
    [500, '250-500ms'],
    [1000, '500ms-1s'],
    [2000, '1-2s'],
    [5000, '2-5s'],
];

/** Drift magnitude bucket label (ms) for sync corrections. */
function driftBucket(driftMs: number): string {
    const absolute = Math.abs(driftMs);
    return DRIFT_BUCKETS.find(([limit]) => absolute < limit)?.[1] ?? 'over-5s';
}

/** Seek-preview target bucketed to 5 s. */
function seekBucketSec(targetMs: number): number {
    return Math.floor(Math.max(0, targetMs) / 5000) * 5;
}

/** Current time rounded to the second for player transition logs. */
function roundedTimeSec(timeSec: number): number {
    return Math.max(0, Math.round(Number.isFinite(timeSec) ? timeSec : 0));
}

/** Router navigation: route name (never the raw path) plus duration and the raw room slug. */
export function logRouteNavigation(routeName: string, durationMs: number, roomId?: string): void {
    emitTelemetryEvent(
        'route.navigation',
        {
            'navigation.duration-ms': Math.max(0, Math.round(durationMs)),
            'route.name': routeName,
            ...roomAttr(roomId),
        },
        'info',
    );
}

/** WebSocket status flip: connecting, open or closed (reconnecting goes via logReconnectAttempt). */
export function logSocketStatus(status: 'connecting' | 'open' | 'closed'): void {
    emitTelemetryEvent('socket.status', { 'socket.status': status }, 'info');
}

/** Each reconnect attempt with its number and scheduled delay. */
export function logReconnectAttempt(attempt: number, delayMs: number): void {
    emitTelemetryEvent(
        'socket.reconnect-attempt',
        { 'reconnect.attempt': attempt, 'reconnect.delay-ms': Math.max(0, Math.round(delayMs)) },
        'info',
    );
}

type RoomJoinOutcome = 'accepted' | 'password_required' | 'invalid_password' | 'rejected';

/** Room join outcome; reason code only, never names or passwords. */
export function logRoomJoin(outcome: RoomJoinOutcome, reasonCode?: string, roomId?: string): void {
    emitTelemetryEvent(
        'room.join',
        {
            'join.outcome': outcome,
            ...(reasonCode !== undefined && reasonCode !== ''
                ? { 'join.reason-code': reasonCode }
                : {}),
            ...roomAttr(roomId),
        },
        'info',
    );
}

/** Snapshot received: counts only, no names or media URLs. */
export function logSnapshotReceived(
    participantCount?: number,
    playlistLength?: number,
    roomId?: string,
): void {
    emitTelemetryEvent(
        'room.snapshot-received',
        {
            ...(participantCount !== undefined ? { 'participant.count': participantCount } : {}),
            ...(playlistLength !== undefined ? { 'playlist.length': playlistLength } : {}),
            ...roomAttr(roomId),
        },
        'info',
    );
}

export type PlayerTransition = 'play' | 'pause' | 'loading-start' | 'loading-end' | 'error';

/** Player state transition with currentTime rounded to the second. Errors carry the media error code only. */
export function logPlayerTransition(
    transition: PlayerTransition,
    currentTimeSec: number,
    mediaErrorCode?: number,
    roomId?: string,
): void {
    emitTelemetryEvent(
        'player.transition',
        {
            'player.time-sec': roundedTimeSec(currentTimeSec),
            'player.transition': transition,
            ...(mediaErrorCode !== undefined ? { 'media.error-code': mediaErrorCode } : {}),
            ...roomAttr(roomId),
        },
        transition === 'error' ? 'error' : 'info',
    );
}

/** One buffer event (a playback stall starting) for the current playlist item. */
export function logBufferEvent(itemId: string | null, roomId?: string): void {
    emitTelemetryEvent(
        'player.buffer',
        {
            ...(itemId !== null && itemId !== '' ? { 'item.id-hash': hashId(itemId) } : {}),
            ...roomAttr(roomId),
        },
        'info',
    );
}

/** Drift correction applied: action plus drift size in ms (bucketed label and 50 ms-rounded value). */
function logDriftCorrection(action: string, driftSec: number | null, roomId?: string): void {
    const driftMs = driftSec === null ? 0 : Math.round(driftSec * 1000);
    emitTelemetryEvent(
        'sync.drift-correction',
        {
            'drift.ms': Math.round(driftMs / 50) * 50,
            'drift.ms-bucket': driftBucket(driftMs),
            'sync.action': action,
            ...roomAttr(roomId),
        },
        'debug',
    );
}

/** Remote seek applied by the sync engine (target rounded to the second). */
function logRemoteSeekApplied(targetSec: number, driftSec: number | null, roomId?: string): void {
    emitTelemetryEvent(
        'sync.remote-seek-applied',
        {
            'drift.ms-bucket': driftBucket(driftSec === null ? 0 : Math.round(driftSec * 1000)),
            'seek.target-sec': roundedTimeSec(targetSec),
            ...roomAttr(roomId),
        },
        'debug',
    );
}

/** Sync tick that applied nothing, and why. */
export function logSyncSkipped(reason: string, roomId?: string): void {
    emitTelemetryEvent(
        'sync.skipped',
        { 'sync.skip-reason': reason, ...roomAttr(roomId) },
        'debug',
    );
}

interface SyncDecisionLike {
    actions: { kind: string; targetSec?: number }[];
    driftSec: number | null;
}

/**
 * One sync-engine tick: a debug log per applied action (drift corrections,
 * remote seeks) or a single skipped log with the reason.
 */
export function logSyncDecision(decision: SyncDecisionLike, roomId?: string): void {
    if (decision.actions.length === 0) {
        logSyncSkipped(decision.driftSec === null ? 'no-drift' : 'in-sync', roomId);
        return;
    }
    for (const action of decision.actions) {
        if (action.kind === 'seek' && typeof action.targetSec === 'number') {
            logRemoteSeekApplied(action.targetSec, decision.driftSec, roomId);
        } else {
            logDriftCorrection(action.kind, decision.driftSec, roomId);
        }
    }
}

let lastSeekPreviewActive: boolean | null = null;

/** Seek-preview send: transitions only (start/stop), target bucketed to 5 s. */
export function logSeekPreview(active: boolean, targetMs?: number | null, roomId?: string): void {
    if (lastSeekPreviewActive === active) {
        return;
    }
    lastSeekPreviewActive = active;
    emitTelemetryEvent(
        'seek.preview',
        {
            'seek.active': active,
            ...(active && typeof targetMs === 'number'
                ? { 'seek.target-bucket-sec': seekBucketSec(targetMs) }
                : {}),
            ...roomAttr(roomId),
        },
        'debug',
    );
}

let presenceSends = 0;
let presenceWindowStart = 0;

/**
 * Presence heartbeat cadence: aggregates sends and emits one debug log per
 * minute with the count instead of logging every send.
 */
export function notePresenceSend(nowMs?: number, roomId?: string): void {
    const now = nowMs ?? Date.now();
    if (presenceWindowStart === 0) {
        presenceWindowStart = now;
    }
    presenceSends += 1;
    if (now - presenceWindowStart >= 60_000) {
        emitTelemetryEvent(
            'presence.send-batch',
            { 'presence.sends-per-min': presenceSends, ...roomAttr(roomId) },
            'debug',
        );
        presenceSends = 0;
        presenceWindowStart = now;
    }
}

/** Preference send: item id hashed, key only (never the value). */
export function logPreferenceSend(itemId: string, key: string): void {
    emitTelemetryEvent(
        'preference.send',
        { 'item.id-hash': hashId(itemId), 'preference.key': key },
        'debug',
    );
}

/** HTTP API failure via the wrappers: method, route template, status, duration. No query, no body. */
export function logApiFailure(
    method: string,
    routeTemplate: string,
    status: number,
    durationMs: number,
): void {
    emitTelemetryEvent(
        'http.client-failure',
        {
            'http.duration-ms': Math.max(0, Math.round(durationMs)),
            'http.method': method,
            'http.route': routeTemplate,
            'http.status': status,
        },
        status >= 500 ? 'error' : 'warn',
    );
}

type AuthFlow = 'login' | 'register' | 'logout' | 'password-change' | 'oidc-login' | 'oidc-link';

/** Auth flow outcome: outcome and HTTP status only, never usernames or passwords. */
export function logAuthOutcome(
    flow: AuthFlow,
    outcome: 'success' | 'error' | 'started',
    status?: number,
): void {
    emitTelemetryEvent(
        'auth.outcome',
        {
            'auth.flow': flow,
            'auth.outcome': outcome,
            ...(status !== undefined ? { 'http.status': status } : {}),
        },
        outcome === 'error' ? 'warn' : 'info',
    );
}
