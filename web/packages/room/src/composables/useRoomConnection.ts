// Room page connection: the socket's lifecycle and status, the route-derived
// room id, the viewer's role and identity refs, and the S2C frames the page's
// features do not own (snapshot, rename, capabilities). The page binds the
// feature handlers once during setup; connect and teardown follow its life.

import type { RoomDetail } from '@bakawatch/api/index.ts';
import type { RoomRole } from '@bakawatch/api/realtime/wire-types.ts';
import {
    type MessageHandler,
    type RoomSocket,
    type SocketStatus,
    type WireMessage,
    ensureAnonymousIdentity,
} from '@bakawatch/api/realtime/ws.ts';
import type { Session } from '@bakawatch/core/composables/useSession.ts';
import { useSessionLoad } from '@bakawatch/core/composables/useSessionLoad.ts';
import { toRoomRole } from '@bakawatch/player/sync.ts';
import { unwrapPayload } from '@bakawatch/playlist/composables/playlistMessages.ts';
import { useRoomToast } from '@bakawatch/shared/composables/useRoomToast.ts';
import { type ComputedRef, type Ref, computed, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import type { RouteLocationNormalizedLoaded, Router } from 'vue-router';

import { useRoomStore } from '../stores/room';
import { useConnectionToast } from './useConnectionToast';
import { useRoomRename } from './useRoomRename';

// S2C frames the room feed owns, handed in by the page.
interface RoomFeedHandlers {
    onSnapshot: (message: WireMessage, joinReply: boolean) => string | null;
    onControl: MessageHandler;
    onPresence: MessageHandler;
    onClock: MessageHandler;
    onCapabilities: MessageHandler;
}

interface RoomConnectionBindings {
    feed: RoomFeedHandlers;
    join: {
        onJoinRejected: MessageHandler;
        onSnapshotSeen: () => void;
    };
    // Cleared when the room is deleted while its dialog is open.
    confirmDelete: Ref<boolean>;
}

interface RoomConnectionOptions {
    socket: RoomSocket;
    route: RouteLocationNormalizedLoaded;
    router: Router;
    session: Ref<Session>;
    fetchMe: () => Promise<Session>;
}

// The refs and computeds the page reads.
interface RoomState {
    canDelete: ComputedRef<boolean>;
    canMutate: ComputedRef<boolean>;
    canSettings: ComputedRef<boolean>;
    connected: Ref<boolean>;
    isOwner: ComputedRef<boolean>;
    role: Ref<RoomRole | null>;
    room: Ref<RoomDetail | null>;
    roomId: ComputedRef<string>;
    selfUid: Ref<string | null>;
    snapshotSeen: Ref<boolean>;
}

// Everything the socket handlers close over.
interface RoomContext {
    awaitingJoinReply: boolean;
    bindings: RoomConnectionBindings | null;
    connectionToast: ReturnType<typeof useConnectionToast>;
    joinedId: string | null;
    loadSession: () => Promise<Session | null>;
    router: Router;
    socket: RoomSocket;
    state: RoomState;
    store: ReturnType<typeof useRoomStore>;
    toasts: ReturnType<typeof useRoomToast>;
}

// Owners and site admins (YouTube mode) may open settings.
function createPermissions(
    role: Ref<RoomRole | null>,
    room: Ref<RoomDetail | null>,
    session: Ref<Session>,
): Pick<RoomState, 'canDelete' | 'canMutate' | 'canSettings' | 'isOwner'> {
    const isOwner = computed(() => role.value === 'owner');
    const canMutate = computed(() => role.value === 'owner' || role.value === 'cohost');
    const canSettings = computed(
        () => room.value !== null && (isOwner.value || session.value.role === 'admin'),
    );
    const canDelete = computed(
        () => room.value !== null && (isOwner.value || session.value.role === 'admin'),
    );
    return { canDelete, canMutate, canSettings, isOwner };
}

function createRoomState(route: RouteLocationNormalizedLoaded, session: Ref<Session>): RoomState {
    const roomId = computed(() =>
        Array.isArray(route.params.id) ? (route.params.id[0] ?? '') : (route.params.id ?? ''),
    );
    const connected = ref(false);
    const role = ref<RoomRole | null>(null);
    const room = ref<RoomDetail | null>(null);
    const selfUid = ref<string | null>(null);
    const snapshotSeen = ref(false);
    return {
        ...createPermissions(role, room, session),
        connected,
        role,
        room,
        roomId,
        selfUid,
        snapshotSeen,
    };
}

// Joins another room on this socket. The new room is another instance, so
// its snapshot must answer the join to be accepted (see the room store).
function switchRoom(context: RoomContext, next: string): void {
    context.joinedId = next;
    context.awaitingJoinReply = true;
    context.state.snapshotSeen.value = false;
    context.state.role.value = null;
    context.state.room.value = { id: next, isOwner: false, itemCount: 0, items: [], slug: next };
    context.socket.rejoin(next);
}

// Sets the room's id and slug from the server and moves the URL with
// them, so later sends and the delete dialog address the room.
function adoptRoomId(context: RoomContext, id: string): void {
    context.joinedId = id;
    if (context.state.room.value !== null) {
        context.state.room.value = { ...context.state.room.value, id, slug: id };
    }
    void context.router.replace({ name: 'room', params: { id } });
}

function handleSnapshot(context: RoomContext, message: WireMessage): void {
    const { bindings, state } = context;
    if (bindings === null) {
        return;
    }
    // The first snapshot after each connect answers this socket's join.
    const joinReply = context.awaitingJoinReply;
    context.awaitingJoinReply = false;
    bindings.join.onSnapshotSeen();
    state.snapshotSeen.value = true;
    const snapshotId = bindings.feed.onSnapshot(message, joinReply);
    if (snapshotId !== null && snapshotId !== state.roomId.value && state.room.value !== null) {
        // The room moved (slug upgrade): adopt the new slug.
        adoptRoomId(context, snapshotId);
    }
}

// A slug rename (the socket's room:renamed or the owner's own PATCH answer)
// moves this page's room state to the new id before the socket and the URL
// follow (useRoomRename). The instance is the same, so the room's state stays:
// the store keeps it, and the id watch below sees the id already joined.
function adoptRenamedRoom(context: RoomContext, next: string): void {
    context.joinedId = next;
    if (context.state.room.value !== null) {
        context.state.room.value = { ...context.state.room.value, id: next, slug: next };
    }
    context.store.renameRoom(next);
}

function applyCapabilitiesRole(
    state: RoomState,
    frame: WireMessage,
    parsed: RoomRole | null,
): void {
    if (parsed) {
        state.role.value = parsed;
        return;
    }
    if (frame.canMutate === true) {
        state.role.value = 'cohost';
        return;
    }
    if (frame.canMutate === false) {
        state.role.value = 'guest';
    }
}

function onCapabilities(context: RoomContext, message: WireMessage): void {
    const { bindings, state } = context;
    const frame = unwrapPayload(message);
    applyCapabilitiesRole(state, frame, toRoomRole(frame));
    if (state.room.value) {
        state.room.value.isOwner = state.role.value === 'owner';
    }
    // Keep the viewer capability (viewerToken + uid) for local-file
    // playback; covers the join mint and viewer:remint rotations.
    bindings?.feed.onCapabilities(message);
}

async function handleRoomDeleted(context: RoomContext): Promise<void> {
    const { bindings, router, toasts } = context;
    if (bindings === null) {
        return;
    }
    bindings.confirmDelete.value = false;
    toasts.warning('Room deleted', 'This room was deleted.', 'room-deleted-toast');
    await router.push('/');
}

async function handleRoomNotFound(context: RoomContext): Promise<void> {
    const { bindings, router, toasts } = context;
    if (bindings === null) {
        return;
    }
    toasts.warning('Room not found', 'This room does not exist.', 'room-not-found-toast');
    await router.push('/');
}

// A join naming a room that is not live: the room was deleted or never
// claimed (the server cannot tell which). Say so and leave; the socket
// never retries.
function onJoinRejected(context: RoomContext, message: WireMessage): void {
    const reason = unwrapPayload(message).reason ?? message.reason;
    if (reason === 'room_not_found') {
        void handleRoomNotFound(context);
        return;
    }
    context.bindings?.join.onJoinRejected(message);
}

// A co-host or the owner removed this viewer: say so on the landing
// page and leave the room. The socket closes with the page.
async function handleRoomKicked(context: RoomContext): Promise<void> {
    context.toasts.warning('You were removed from this room');
    await context.router.push('/');
}

function connectSocket(context: RoomContext, id: string, me: Session): void {
    if (me.userId === null) {
        const identity = ensureAnonymousIdentity();
        context.state.selfUid.value = identity.uid;
        context.socket.connect({
            roomId: id,
            sessionKind: 'room',
            userId: identity.uid,
            userSecret: identity.secret,
        });
        return;
    }
    context.state.selfUid.value = me.userId;
    context.socket.connect({
        roomId: id,
        sessionKind: 'room',
        username: (me.displayName ?? '').trim() !== '' ? me.displayName : (me.username ?? 'Member'),
    });
}

// Loads the session, sets the room shell, and joins the room as the
// viewer. The room already exists (created over REST). A failed session
// load leaves the page on its retry state.
async function connectRoom(context: RoomContext): Promise<void> {
    const { state } = context;
    const me = await context.loadSession();
    if (me === null) {
        return;
    }
    const id = state.roomId.value;
    context.joinedId = id;
    state.room.value = { id, isOwner: false, itemCount: 0, items: [], slug: id };
    connectSocket(context, id, me);
}

function updateStatus(context: RoomContext, status: SocketStatus): void {
    context.state.connected.value = status === 'open';
    if (status === 'open') {
        context.awaitingJoinReply = true;
    }
    context.connectionToast.onStatus(status);
}

function registerSocketHandlers(
    context: RoomContext,
    socket: RoomSocket,
    bindings: RoomConnectionBindings,
): void {
    socket.on('room:snapshot', (message) => handleSnapshot(context, message));
    socket.on('room:control', bindings.feed.onControl);
    socket.on('presence:batch', bindings.feed.onPresence);
    socket.on('session:capabilities', (message) => onCapabilities(context, message));
    socket.on('session:clock', bindings.feed.onClock);
    socket.on('room:deleted', () => void handleRoomDeleted(context));
    socket.on('room:kicked', () => void handleRoomKicked(context));
    socket.on('room:join:rejected', (message) => onJoinRejected(context, message));
}

function mountRoom(context: RoomContext): void {
    const { bindings, socket } = context;
    if (bindings === null) {
        return;
    }
    socket.onStatusChange = (status) => updateStatus(context, status);
    registerSocketHandlers(context, socket, bindings);
    void connectRoom(context);
}

function bindRoom(context: RoomContext, next: RoomConnectionBindings): void {
    context.bindings = next;
    onMounted(() => mountRoom(context));
    onBeforeUnmount(() => {
        context.connectionToast.dispose();
        context.toasts.dispose();
        context.socket.close();
    });
}

export function useRoomConnection(options: RoomConnectionOptions) {
    const { socket, route, router, session, fetchMe } = options;
    const sessionLoad = useSessionLoad(fetchMe);
    const context: RoomContext = {
        awaitingJoinReply: true,
        bindings: null,
        connectionToast: useConnectionToast(),
        joinedId: null,
        loadSession: sessionLoad.load,
        router,
        socket,
        state: createRoomState(route, session),
        store: useRoomStore(),
        toasts: useRoomToast(),
    };
    // The socket-side rename (room:renamed) and the REST rename answer share
    // one move: joinedId, the room shell and the store follow, then the socket
    // re-joins and the URL moves.
    const rename = useRoomRename({
        beforeMove: (next) => adoptRenamedRoom(context, next),
        routeName: 'room',
        router,
        socket,
    });

    // The route moved to another room while this page stays mounted (My rooms,
    // a link). A rename moved joinedId first (adoptRenamedRoom), so only a
    // different id resets the room.
    watch(context.state.roomId, (next) => {
        if (next === context.joinedId) {
            return;
        }
        switchRoom(context, next);
    });

    return {
        ...context.state,
        bind: (next: RoomConnectionBindings) => bindRoom(context, next),
        handleRoomDeleted: () => handleRoomDeleted(context),
        renameTo: rename.moveTo,
        retrySession: () => connectRoom(context),
        sessionFailed: sessionLoad.failed,
    };
}
