// Room WebSocket client: GET /api/ws with the flat envelope
// `{type, requestId?, sourceUserId?, ...fields}` (PLAN §2.2, §2.3).
// Transport is the generated client; RoomSocket keeps its reconnect loop,
// room:join protocol, requestId stamping, and flat-envelope narrowing.

import { logReconnectAttempt, logSocketStatus } from '../telemetry/events';
import {
    BakasyncWebSocketAPIClient,
    type ClientMessage,
    type ServerMessage,
    type ServerMessageType,
} from './generated/client';

export interface WireMessage {
    type: string;
    requestId?: string | null;
    sourceUserId?: string | null;
    [field: string]: unknown;
}

export type SocketStatus = 'connecting' | 'open' | 'reconnecting' | 'closed';

export interface RoomJoinInput {
    // Absent or blank: the server generates a random slug (PLAN §2.8).
    roomId?: string | null;
    userId?: string | null;
    userSecret?: string | null;
    username?: string | null;
    // Join password (PLAN §2.4): create-seed or explicit retry only; in memory only.
    joinPassword?: string | null;
    sessionKind?: 'room' | 'player' | 'control' | 'embed';
    // Seed media URL for new rooms (PLAN §2.1, §2.8); ignored on join.
    initialMediaUrl?: string | null;
}

export type MessageHandler = (message: WireMessage) => void;

export type Unsubscribe = () => void;

const ANON_UID_KEY = 'bakasync.anon.uid';
const ANON_SECRET_KEY = 'bakasync.anon.secret';
const RECONNECT_BASE_MS = 500;
const RECONNECT_MAX_MS = 10_000;

// Runtime copy of the ServerMessage union's `type` members (a renamed wire type fails the build).
const KNOWN_SERVER_TYPES: readonly ServerMessageType[] = [
    'room:snapshot',
    'room:control',
    'room:deleted',
    'room:join:rejected',
    'room:admission:changed',
    'session:capabilities',
    'session:clock',
    'presence:batch',
    'room:error',
    'playlist:preview:result',
    'playlist:import:result',
    'local-media:read',
    'local-media:ready',
    'local-media:webrtc:signal',
];

function randomSecret(): string {
    const bytes = new Uint8Array(24);
    crypto.getRandomValues(bytes);
    let binary = '';
    for (const byte of bytes) {
        binary += String.fromCharCode(byte);
    }
    return btoa(binary).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
}

// Anonymous identity (PLAN §5): a userId + userSecret pair kept in
// localStorage (session-cookie users never send this pair).
export function ensureAnonymousIdentity(): { uid: string; secret: string } {
    let uid = window.localStorage.getItem(ANON_UID_KEY);
    let secret = window.localStorage.getItem(ANON_SECRET_KEY);
    if (!uid || !secret) {
        uid = uid && uid.length > 0 ? uid : crypto.randomUUID();
        secret = secret && secret.length > 0 ? secret : randomSecret();
        window.localStorage.setItem(ANON_UID_KEY, uid);
        window.localStorage.setItem(ANON_SECRET_KEY, secret);
    }
    return { uid, secret };
}

// Read the stored anonymous pair without creating one (null when the socket
// never joined anonymously). REST playlist calls attach it the same way
// room:join does; logged-in callers have no pair and use the session cookie.
export function readAnonymousIdentity(): { uid: string; secret: string } | null {
    const uid = window.localStorage.getItem(ANON_UID_KEY);
    const secret = window.localStorage.getItem(ANON_SECRET_KEY);
    return uid && secret ? { uid, secret } : null;
}

function newRequestId(): string {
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
// deeper after SYNC-194, so hoist `position`, `state`, `security`, and
// `outcome` as well.
function flattenMessage(message: WireMessage): WireMessage {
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
        if (typeof position.currentIndex === 'number' && flat.currentIndex === undefined) {
            flat.currentIndex = position.currentIndex;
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
            if (typeof statePosition.currentIndex === 'number' && flat.currentIndex === undefined) {
                flat.currentIndex = statePosition.currentIndex;
            }
        }
        if (typeof state.structuralRevision === 'number' && flat.structuralRevision === undefined) {
            flat.structuralRevision = state.structuralRevision;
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

function backoffDelayMs(attempt: number): number {
    return (
        Math.min(RECONNECT_MAX_MS, RECONNECT_BASE_MS * 2 ** attempt) * (0.8 + Math.random() * 0.4)
    );
}

export class RoomSocket {
    status: SocketStatus = 'connecting';
    onStatusChange: ((status: SocketStatus) => void) | null = null;

    private client: BakasyncWebSocketAPIClient | null = null;
    private bridged = new Set<string>();
    private handlers = new Map<string, Set<MessageHandler>>();
    private joinInput: RoomJoinInput | null = null;
    private reconnectTimer: number | null = null;
    private attempts = 0;
    private closed = false;
    private joinRejected = false;

    connect(join: RoomJoinInput): void {
        this.closed = false;
        this.joinRejected = false;
        this.joinInput = { ...join };
        this.open();
    }

    send(message: Record<string, unknown> & { type: string }): boolean {
        const client = this.client;
        if (!client?.isOpen) {
            return false;
        }
        const envelope: WireMessage = { requestId: newRequestId(), ...message };
        try {
            client.send(envelope as unknown as ClientMessage);
        } catch {
            return false;
        }
        return true;
    }

    // Raw binary send for the G03 local-media:chunk fast path (JSON base64 stays the fallback).
    sendBinary(bytes: Uint8Array<ArrayBuffer>): boolean {
        const client = this.client;
        if (!client?.isOpen) {
            return false;
        }
        try {
            client.sendBinary(bytes);
        } catch {
            return false;
        }
        return true;
    }

    on(type: string, handler: MessageHandler): Unsubscribe {
        let set = this.handlers.get(type);
        if (!set) {
            set = new Set();
            this.handlers.set(type, set);
        }
        set.add(handler);
        const client = this.client;
        if (client) {
            const targets = type === '*' ? KNOWN_SERVER_TYPES : [type];
            for (const target of targets) {
                this.bridge(client, target);
            }
        }
        return () => {
            set?.delete(handler);
        };
    }

    close(): void {
        this.closed = true;
        this.clearReconnectTimer();
        this.setStatus('closed');
        this.client?.close();
        this.client = null;
    }

    // Re-send room:join with a join password after a rejection (PLAN §2.4); memory only.
    retryJoin(joinPassword: string): boolean {
        if (!this.joinInput) {
            return false;
        }
        this.joinRejected = false;
        this.joinInput = { ...this.joinInput, joinPassword };
        if (this.client?.isOpen) {
            this.sendJoin(this.joinInput);
            return true;
        }
        this.open();
        return true;
    }

    private setStatus(status: SocketStatus): void {
        this.status = status;
        this.onStatusChange?.(status);
        // Reconnecting is logged with attempt/delay in scheduleReconnect; the
        // re-open in open() would only duplicate it.
        if (status !== 'reconnecting') {
            logSocketStatus(status);
        }
    }

    private open(): void {
        this.clearReconnectTimer();
        this.setStatus(this.attempts === 0 ? 'connecting' : 'reconnecting');
        const client = new BakasyncWebSocketAPIClient();
        this.client = client;
        this.bridged.clear();
        // Bridge every known server type (so '*' sees all frames) plus any extra subscribed string.
        for (const type of KNOWN_SERVER_TYPES) {
            this.bridge(client, type);
        }
        for (const type of this.handlers.keys()) {
            if (type !== '*') {
                this.bridge(client, type);
            }
        }
        // No inbound binary frames in the room protocol; drop them.
        client.onBinary(() => {});
        // A close while this socket is current (not one we closed on purpose) runs the backoff reconnect.
        client.onClose(() => {
            if (this.client !== client || this.closed) {
                return;
            }
            this.client = null;
            this.scheduleReconnect();
        });
        void client.connect().then(
            () => {
                if (this.client !== client || this.closed) {
                    client.close();
                    return;
                }
                this.attempts = 0;
                this.setStatus('open');
                if (this.joinInput) {
                    this.sendJoin(this.joinInput);
                }
            },
            () => {
                if (this.client !== client) {
                    return;
                }
                this.client = null;
                this.scheduleReconnect();
            },
        );
    }

    private bridge(client: BakasyncWebSocketAPIClient, type: string): void {
        if (this.bridged.has(type)) {
            return;
        }
        this.bridged.add(type);
        client.on(type as ServerMessageType, (message) => {
            this.dispatch(asKnownMessage(flattenMessage(message as unknown as WireMessage)));
        });
    }

    private scheduleReconnect(): void {
        if (this.closed || this.joinRejected) {
            return;
        }
        const delay = backoffDelayMs(this.attempts);
        logReconnectAttempt(this.attempts + 1, delay);
        this.attempts += 1;
        this.setStatus('reconnecting');
        this.reconnectTimer = window.setTimeout(() => {
            if (!this.closed && !this.joinRejected) {
                this.open();
            }
        }, delay);
    }

    private sendJoin(join: RoomJoinInput): void {
        const client = this.client;
        if (!client?.isOpen) {
            return;
        }
        const target = typeof join.roomId === 'string' ? join.roomId.trim() : '';
        const envelope: Record<string, unknown> = {
            type: 'room:join',
            requestId: newRequestId(),
            sessionKind: join.sessionKind ?? 'room',
        };
        // A missing roomId asks the server for a random slug; a blank one
        // is the same after the server trims, so omit both.
        if (target !== '') {
            envelope.roomId = target;
        }
        // Anonymous callers prove ownership with the stored pair (PLAN §5).
        if (join.userId && join.userSecret) {
            envelope.userId = join.userId;
            envelope.userSecret = join.userSecret;
        }
        if (join.username) {
            envelope.username = join.username;
        }
        if (typeof join.joinPassword === 'string' && join.joinPassword !== '') {
            envelope.joinPassword = join.joinPassword;
        }
        if (typeof join.initialMediaUrl === 'string' && join.initialMediaUrl !== '') {
            envelope.initialMediaUrl = join.initialMediaUrl;
        }
        try {
            client.send(envelope as unknown as ClientMessage);
        } catch {
            // A close racing the join drops the envelope; the reconnect
            // re-sends the stored join input on open.
        }
    }

    private dispatch(message: ServerMessage | WireMessage): void {
        if (message.type === 'room:snapshot' || message.type === 'session:capabilities') {
            // A successful join clears the rejection latch so later
            // disconnects reconnect (keeping a retried join password).
            this.joinRejected = false;
        }
        if (message.type === 'room:join:rejected' || message.type === 'room:error') {
            // Rejections carry `reason`, errors `code`; either stops the
            // reconnect loop for a rejected join.
            const marker = (message as WireMessage).code ?? (message as WireMessage).reason;
            if (typeof marker === 'string' && marker !== '') {
                this.joinRejected = message.type === 'room:join:rejected';
            }
        }
        this.handlers.get(message.type)?.forEach((handler) => {
            handler(message as WireMessage);
        });
        this.handlers.get('*')?.forEach((handler) => {
            handler(message as WireMessage);
        });
    }

    private clearReconnectTimer(): void {
        if (this.reconnectTimer !== null) {
            window.clearTimeout(this.reconnectTimer);
            this.reconnectTimer = null;
        }
    }
}
