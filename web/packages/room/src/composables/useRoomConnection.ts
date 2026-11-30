// Room page connection: the socket's lifecycle and status, the route-derived
// room id, the viewer's role and identity refs, and the S2C frames the page's
// features do not own (snapshot, rename, capabilities). The page binds the
// feature handlers once during setup; connect and teardown follow its life.

import type { RoomDetail } from '@bakawatch/api/index.ts';
import type { RoomRole } from '@bakawatch/api/realtime/wire-types.ts';
import {
    ensureAnonymousIdentity,
    type MessageHandler,
    type RoomSocket,
    type WireMessage,
} from '@bakawatch/api/realtime/ws.ts';
import type { Session } from '@bakawatch/core/composables/useSession.ts';
import { useSessionLoad } from '@bakawatch/core/composables/useSessionLoad.ts';
import { toRoomRole } from '@bakawatch/player/sync.ts';
import { unwrapPayload } from '@bakawatch/playlist/composables/playlistMessages.ts';
import { useRoomToast } from '@bakawatch/shared/composables/useRoomToast.ts';
import { computed, onBeforeUnmount, onMounted, type Ref, ref, watch } from 'vue';
import type { RouteLocationNormalizedLoaded, Router } from 'vue-router';
import { useConnectionToast } from './useConnectionToast';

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

export function useRoomConnection(options: RoomConnectionOptions) {
    const { socket, route, router, session, fetchMe } = options;
    const connectionToast = useConnectionToast();
    const toasts = useRoomToast();
    const { failed: sessionFailed, load: loadSession } = useSessionLoad(fetchMe);

    const room = ref<RoomDetail | null>(null);
    const connected = ref(false);
    const role = ref<RoomRole | null>(null);
    const selfUid = ref<string | null>(null);
    const snapshotSeen = ref(false);

    const roomId = computed(() =>
        Array.isArray(route.params.id) ? (route.params.id[0] ?? '') : (route.params.id ?? ''),
    );

    const isOwner = computed(() => role.value === 'owner');
    const canMutate = computed(() => role.value === 'owner' || role.value === 'cohost');
    // Owners and site admins (YouTube mode) may open settings.
    const canSettings = computed(
        () => room.value !== null && (isOwner.value || session.value.role === 'admin'),
    );
    const canDelete = computed(
        () => room.value !== null && (isOwner.value || session.value.role === 'admin'),
    );

    // The page's feature handlers, bound once during setup (before mount).
    let bindings: RoomConnectionBindings | null = null;
    // True from each socket open until the snapshot that answers its join.
    let awaitingJoinReply = true;
    // The room id this socket is joined to; the URL may lag or lead it.
    let joinedId: string | null = null;

    // The route moved to another room while this page stays mounted (My rooms,
    // a link). The page's own rename and slug upgrade already moved the socket
    // and set joinedId, so only a different id gets here.
    watch(roomId, (next) => {
        if (bindings === null || joinedId === null || next === '' || next === joinedId) {
            return;
        }
        switchRoom(next);
    });

    // Joins another room on this socket. The new room is another instance, so
    // its snapshot must answer the join to be accepted (see the room store).
    function switchRoom(next: string): void {
        joinedId = next;
        awaitingJoinReply = true;
        snapshotSeen.value = false;
        role.value = null;
        room.value = { id: next, slug: next, isOwner: false, itemCount: 0, items: [] };
        socket.rejoin(next);
    }

    function handleSnapshot(message: WireMessage): void {
        if (bindings === null) {
            return;
        }
        // The first snapshot after each connect answers this socket's join.
        const joinReply = awaitingJoinReply;
        awaitingJoinReply = false;
        bindings.join.onSnapshotSeen();
        snapshotSeen.value = true;
        const snapshotId = bindings.feed.onSnapshot(message, joinReply);
        if (snapshotId !== null && snapshotId !== roomId.value && room.value !== null) {
            // The room moved (slug upgrade): adopt the new slug.
            adoptRoomId(snapshotId);
        }
    }

    // Sets the room's id and slug from the server and moves the URL with
    // them, so later sends and the delete dialog address the room.
    function adoptRoomId(id: string): void {
        joinedId = id;
        if (room.value !== null) {
            room.value = { ...room.value, id, slug: id };
        }
        void router.replace({ name: 'room', params: { id } });
    }

    // The room moved to a new slug (sent on the old slug's channel): join
    // the new one and move the URL. The owner's own PATCH answer may have
    // moved already; the re-join is harmless then.
    function onSocketRenamed(message: WireMessage): void {
        const next = unwrapPayload(message).nextRoomId;
        if (typeof next !== 'string' || next === '') {
            return;
        }
        socket.rejoin(next);
        adoptRoomId(next);
    }

    function onCapabilities(message: WireMessage): void {
        const frame = unwrapPayload(message);
        const parsed = toRoomRole(frame);
        if (parsed) {
            role.value = parsed;
        } else if (frame.canMutate === true) {
            role.value = 'cohost';
        } else if (frame.canMutate === false) {
            role.value = 'guest';
        }
        if (room.value) {
            room.value.isOwner = role.value === 'owner';
        }
        // Keep the viewer capability (viewerToken + uid) for local-file
        // playback; covers the join mint and viewer:remint rotations.
        bindings?.feed.onCapabilities(message);
    }

    async function handleRoomDeleted(): Promise<void> {
        if (bindings === null) {
            return;
        }
        bindings.confirmDelete.value = false;
        toasts.warning('Room deleted', 'This room was deleted.', 'room-deleted-toast');
        await router.push('/');
    }

    async function handleRoomNotFound(): Promise<void> {
        if (bindings === null) {
            return;
        }
        toasts.warning('Room not found', 'This room does not exist.', 'room-not-found-toast');
        await router.push('/');
    }

    // A join naming a room that is not live: the room was deleted or never
    // claimed (the server cannot tell which). Say so and leave; the socket
    // never retries.
    function onJoinRejected(message: WireMessage): void {
        const reason = unwrapPayload(message).reason ?? message.reason;
        if (reason === 'room_not_found') {
            void handleRoomNotFound();
            return;
        }
        bindings?.join.onJoinRejected(message);
    }

    // A co-host or the owner removed this viewer: say so on the landing
    // page and leave the room. The socket closes with the page.
    async function handleRoomKicked(): Promise<void> {
        toasts.warning('You were removed from this room');
        await router.push('/');
    }

    // Loads the session, sets the room shell, and joins the room as the
    // viewer. The room already exists (created over REST). A failed session
    // load leaves the page on its retry state.
    async function connectRoom(): Promise<void> {
        const me = await loadSession();
        if (me === null) {
            return;
        }
        const id = roomId.value;
        joinedId = id;
        room.value = { id, slug: id, isOwner: false, itemCount: 0, items: [] };
        if (me.userId === null) {
            const identity = ensureAnonymousIdentity();
            selfUid.value = identity.uid;
            socket.connect({
                roomId: id,
                userId: identity.uid,
                userSecret: identity.secret,
                sessionKind: 'room',
            });
        } else {
            selfUid.value = me.userId;
            socket.connect({
                roomId: id,
                username:
                    (me.displayName ?? '').trim() !== ''
                        ? me.displayName
                        : (me.username ?? 'Member'),
                sessionKind: 'room',
            });
        }
    }

    // Registers the socket handlers and the connect/teardown lifecycle. Call
    // once per page setup, after the feature handlers exist.
    function bind(next: RoomConnectionBindings): void {
        bindings = next;
        onMounted(() => {
            if (bindings === null) {
                return;
            }
            socket.onStatusChange = (status) => {
                connected.value = status === 'open';
                if (status === 'open') {
                    awaitingJoinReply = true;
                }
                connectionToast.onStatus(status);
            };
            socket.on('room:snapshot', handleSnapshot);
            socket.on('room:control', bindings.feed.onControl);
            socket.on('presence:batch', bindings.feed.onPresence);
            socket.on('session:capabilities', onCapabilities);
            socket.on('session:clock', bindings.feed.onClock);
            socket.on('room:deleted', () => void handleRoomDeleted());
            socket.on('room:renamed', onSocketRenamed);
            socket.on('room:kicked', () => void handleRoomKicked());
            socket.on('room:join:rejected', onJoinRejected);
            void connectRoom();
        });

        onBeforeUnmount(() => {
            connectionToast.dispose();
            toasts.dispose();
            socket.close();
        });
    }

    return {
        room,
        roomId,
        connected,
        role,
        selfUid,
        snapshotSeen,
        isOwner,
        canMutate,
        canSettings,
        canDelete,
        bind,
        handleRoomDeleted,
        sessionFailed,
        retrySession: connectRoom,
    };
}
