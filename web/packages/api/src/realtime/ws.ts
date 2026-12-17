// Room WebSocket client: GET /api/ws with the flat envelope
// `{type, requestId?, sourceUserId?, ...fields}`.
// Transport is the generated client; RoomSocket keeps its reconnect loop,
// room:join protocol, and requestId stamping. Frame flattening and
// narrowing live in ./envelope.

import { logReconnectAttempt, logSocketStatus } from '@bakawatch/shared/telemetry/events.ts';

import { asKnownMessage, flattenMessage, newRequestId } from './envelope';
import {
    BakawatchWebSocketAPIClient,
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

interface RoomJoinInput {
    // The room to join. A join never creates: a room that is not live is
    // refused with room_not_found (rooms come from POST /api/rooms).
    roomId: string;
    userId?: string | null;
    userSecret?: string | null;
    username?: string | null;
    // Join password: explicit retry only; in memory only.
    joinPassword?: string | null;
    sessionKind?: 'room' | 'player' | 'control' | 'embed';
}

export type MessageHandler = (message: WireMessage) => void;

type Unsubscribe = () => void;

const ANON_UID_KEY = 'bakawatch.anon.uid';
const ANON_SECRET_KEY = 'bakawatch.anon.secret';
const RECONNECT_BASE_MS = 500;
const RECONNECT_MAX_MS = 10_000;

// Runtime copy of the ServerMessage union's `type` members (a renamed wire type fails the build).
const KNOWN_SERVER_TYPES: readonly ServerMessageType[] = [
    'room:snapshot',
    'room:control',
    'room:deleted',
    'room:renamed',
    'room:kicked',
    'room:join:rejected',
    'room:admission:changed',
    'session:capabilities',
    'session:clock',
    'presence:batch',
    'room:error',
    'playlist:preview:result',
    'local-media:read',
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

// Anonymous identity: a userId + userSecret pair kept in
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
    return { secret, uid };
}

// Read the stored anonymous pair without creating one (null when the socket
// never joined anonymously). REST playlist calls attach it the same way
// room:join does; logged-in callers have no pair and use the session cookie.
export function readAnonymousIdentity(): { uid: string; secret: string } | null {
    const uid = window.localStorage.getItem(ANON_UID_KEY);
    const secret = window.localStorage.getItem(ANON_SECRET_KEY);
    return uid && secret ? { secret, uid } : null;
}

function backoffDelayMs(attempt: number): number {
    return (
        Math.min(RECONNECT_MAX_MS, RECONNECT_BASE_MS * 2 ** attempt) * (0.8 + Math.random() * 0.4)
    );
}

export class RoomSocket {
    status: SocketStatus = 'connecting';
    onStatusChange: ((status: SocketStatus) => void) | null = null;

    private client: BakawatchWebSocketAPIClient | null = null;
    private bridged = new Set<string>();
    private handlers = new Map<string, Set<MessageHandler>>();
    private statusHandlers = new Set<(status: SocketStatus) => void>();
    private joinInput: RoomJoinInput | null = null;
    private reconnectTimer: number | null = null;
    private attempts = 0;
    private closed = false;
    private joinRejected = false;
    // Set by a room:deleted frame. The room is gone, so no reconnect may send
    // room:join again (the rejoin would be refused as room_not_found anyway).
    private roomGone = false;
    // Rooms this socket left by a rejoin. Their frames can still arrive after
    // the new room's snapshot (the server fans presence out late), so they are
    // dropped for as long as the socket stays on another room.
    private leftRoomIds = new Set<string>();

    connect(join: RoomJoinInput): void {
        this.closed = false;
        this.joinRejected = false;
        this.roomGone = false;
        this.leftRoomIds.clear();
        this.joinInput = { ...join };
        this.open();
    }

    send(message: Record<string, unknown> & { type: string }): boolean {
        const { client } = this;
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

    // Raw binary send for the local-media:chunk fast path (JSON base64 stays the fallback).
    sendBinary(bytes: Uint8Array<ArrayBuffer>): boolean {
        const { client } = this;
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
        const set = this.handlerSet(type);
        set.add(handler);
        const { client } = this;
        if (client) {
            this.bridgeSubscriptions(client, type);
        }
        return () => {
            set.delete(handler);
        };
    }

    // Status listeners beside onStatusChange, which the room pages own. Each
    // subscriber gets every change; the returned function removes it.
    onStatus(handler: (status: SocketStatus) => void): Unsubscribe {
        this.statusHandlers.add(handler);
        return () => {
            this.statusHandlers.delete(handler);
        };
    }

    private handlerSet(type: string): Set<MessageHandler> {
        let set = this.handlers.get(type);
        if (!set) {
            set = new Set();
            this.handlers.set(type, set);
        }
        return set;
    }

    private bridgeSubscriptions(client: BakawatchWebSocketAPIClient, type: string): void {
        const targets = type === '*' ? KNOWN_SERVER_TYPES : [type];
        for (const target of targets) {
            this.bridge(client, target);
        }
    }

    private bridgeKnownTypes(client: BakawatchWebSocketAPIClient): void {
        // Bridge every known server type (so '*' sees all frames) plus any extra subscribed string.
        for (const type of KNOWN_SERVER_TYPES) {
            this.bridge(client, type);
        }
        for (const type of this.handlers.keys()) {
            if (type !== '*') {
                this.bridge(client, type);
            }
        }
    }

    private onClientConnected(client: BakawatchWebSocketAPIClient): void {
        if (this.client !== client || this.closed) {
            client.close();
            return;
        }
        this.attempts = 0;
        this.setStatus('open');
        if (this.joinInput) {
            this.sendJoin(this.joinInput);
        }
    }

    private onClientFailed(client: BakawatchWebSocketAPIClient): void {
        if (this.client !== client) {
            return;
        }
        this.client = null;
        this.scheduleReconnect();
    }

    private onClientClosed(client: BakawatchWebSocketAPIClient): void {
        if (this.client !== client || this.closed) {
            return;
        }
        this.client = null;
        this.scheduleReconnect();
    }

    close(): void {
        this.closed = true;
        this.clearReconnectTimer();
        this.setStatus('closed');
        this.client?.close();
        this.client = null;
    }

    // Re-send room:join with a join password after a rejection; memory only.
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

    // Re-join under a new room id (slug rename). Later reconnects use it too;
    // the server answers the join with a fresh room:snapshot.
    rejoin(roomId: string): void {
        if (!this.joinInput) {
            return;
        }
        if (this.joinInput.roomId !== roomId) {
            this.leftRoomIds.add(this.joinInput.roomId);
            this.leftRoomIds.delete(roomId);
        }
        this.joinInput = { ...this.joinInput, roomId };
        if (this.client?.isOpen) {
            this.sendJoin(this.joinInput);
        }
    }

    private setStatus(status: SocketStatus): void {
        this.status = status;
        this.onStatusChange?.(status);
        for (const handler of this.statusHandlers) {
            handler(status);
        }
        // Reconnecting is logged with attempt/delay in scheduleReconnect; the
        // re-open in open() would only duplicate it.
        if (status !== 'reconnecting') {
            logSocketStatus(status);
        }
    }

    private open(): void {
        this.clearReconnectTimer();
        this.setStatus(this.attempts === 0 ? 'connecting' : 'reconnecting');
        const client = new BakawatchWebSocketAPIClient();
        this.client = client;
        this.bridged.clear();
        this.bridgeKnownTypes(client);
        // No inbound binary frames in the room protocol; drop them.
        client.onBinary(() => {});
        // A close while this socket is current (not one we closed on purpose) runs the backoff reconnect.
        client.onClose(() => {
            this.onClientClosed(client);
        });
        void client.connect().then(
            () => {
                this.onClientConnected(client);
            },
            () => {
                this.onClientFailed(client);
            },
        );
    }

    private bridge(client: BakawatchWebSocketAPIClient, type: string): void {
        if (this.bridged.has(type)) {
            return;
        }
        this.bridged.add(type);
        client.on(type as ServerMessageType, (message) => {
            this.dispatch(asKnownMessage(flattenMessage(message as unknown as WireMessage)));
        });
    }

    private scheduleReconnect(): void {
        if (this.closed || this.joinRejected || this.roomGone) {
            return;
        }
        const delay = backoffDelayMs(this.attempts);
        logReconnectAttempt(this.attempts + 1, delay);
        this.attempts += 1;
        this.setStatus('reconnecting');
        this.reconnectTimer = window.setTimeout(() => {
            if (!this.closed && !this.joinRejected && !this.roomGone) {
                this.open();
            }
        }, delay);
    }

    private joinEnvelope(join: RoomJoinInput): Record<string, unknown> {
        const envelope: Record<string, unknown> = {
            requestId: newRequestId(),
            roomId: join.roomId.trim(),
            sessionKind: join.sessionKind ?? 'room',
            type: 'room:join',
        };
        // Anonymous callers prove ownership with the stored pair.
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
        return envelope;
    }

    private sendJoin(join: RoomJoinInput): void {
        const { client } = this;
        if (!client?.isOpen) {
            return;
        }
        const envelope = this.joinEnvelope(join);
        try {
            client.send(envelope as unknown as ClientMessage);
        } catch {
            // A close racing the join drops the envelope; the reconnect
            // re-sends the stored join input on open.
        }
    }

    private dispatch(message: ServerMessage | WireMessage): void {
        if (this.isLeftRoomFrame(message)) {
            return;
        }
        if (message.type === 'room:deleted') {
            // The server closes member sockets after this frame; the close
            // must not start a reconnect (the room is gone).
            this.roomGone = true;
        }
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

    // True for a frame of a room this socket left (see leftRoomIds).
    private isLeftRoomFrame(message: ServerMessage | WireMessage): boolean {
        const { roomId } = message as WireMessage;
        return typeof roomId === 'string' && this.leftRoomIds.has(roomId);
    }

    private clearReconnectTimer(): void {
        if (this.reconnectTimer !== null) {
            window.clearTimeout(this.reconnectTimer);
            this.reconnectTimer = null;
        }
    }
}
