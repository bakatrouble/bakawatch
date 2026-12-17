<script setup lang="ts">
import type { RoomRole } from '@bakawatch/api/realtime/wire-types.ts';
import {
    RoomSocket,
    type WireMessage,
    ensureAnonymousIdentity,
} from '@bakawatch/api/realtime/ws.ts';
import SessionLoadError from '@bakawatch/common/components/SessionLoadError.vue';
import { readHashIdentity } from '@bakawatch/core/composables/useHashIdentity.ts';
import { useSession } from '@bakawatch/core/composables/useSession.ts';
import { useSessionLoad } from '@bakawatch/core/composables/useSessionLoad.ts';
import RoomPlayer, { type RoomPlayerApi } from '@bakawatch/player/components/RoomPlayer.vue';
import {
    providePlaybackRateSender,
    providePlaybackRights,
} from '@bakawatch/player/playback-rights.ts';
import { roomRateFrame } from '@bakawatch/player/room-speed.ts';
import {
    getLastRttMs,
    observeServerNowMs,
    serverNowEstimateMs,
} from '@bakawatch/player/server-clock.ts';
import {
    type RoomPlayback,
    decideSyncAction,
    toRoomPlayback,
    toRoomRole,
} from '@bakawatch/player/sync.ts';
import { parseSnapshotItems } from '@bakawatch/playlist/composables/playlistMessages.ts';
import {
    logRoomJoin,
    logSnapshotReceived,
    logSyncDecision,
    logSyncSkipped,
} from '@bakawatch/shared/telemetry/events.ts';
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import { useRoute, useRouter } from 'vue-router';

import JoinPasswordPrompt from '../components/JoinPasswordPrompt.vue';
import { useRoomRename } from '../composables/useRoomRename';
import { isHlsSource } from '../stores/room-local-source';

interface PlayerItem {
    id: string;
    name: string;
    playableUrl?: string;
    sourceUrl?: string;
}

const route = useRoute();
const router = useRouter();
const { fetchMe } = useSession();
const { failed: sessionFailed, load: loadSession } = useSessionLoad(fetchMe);
const socket = new RoomSocket();
// The room's slug rename moves the socket and the URL (roomId follows the route).
useRoomRename({ routeName: 'player', router, socket });

const error = ref('');
const connected = ref(false);
// Join-password gate: set when room:join is rejected
// with password_required / invalid_password; submit resends room:join
// with joinPassword through socket.retryJoin (same identity).
const needsPassword = ref(false);
const passwordInvalid = ref(false);
const items = ref<PlayerItem[] | null>(null);
const playback = ref<RoomPlayback | null>(null);
const role = ref<RoomRole | null>(null);
const playerRef = ref<RoomPlayerApi | null>(null);
let joinLogged = false;

const roomId = computed(() =>
    Array.isArray(route.params.id) ? (route.params.id[0] ?? '') : (route.params.id ?? ''),
);

// Playback commands leave this surface only for owner/co-host identities.
const canMutate = computed(() => role.value === 'owner' || role.value === 'cohost');

const currentSrc = computed(() => {
    const list = items.value;
    if (!list || list.length === 0) {
        return '';
    }
    const item = list[0] ?? null;
    if (!item) {
        return '';
    }
    const url = item.playableUrl ?? item.sourceUrl;
    return typeof url === 'string' ? url : '';
});

const isHls = computed(() => isHlsSource(currentSrc.value));
const roomRate = computed(() => playback.value?.playbackRate ?? 1);

function resolveSyncDecision(
    target: RoomPlayerApi,
    roomState: RoomPlayback,
): ReturnType<typeof decideSyncAction> | null {
    const local = target.getLocalState();
    if (!local) {
        logSyncSkipped('no-local-state', roomId.value);
        return null;
    }
    const decision = decideSyncAction(local, roomState, serverNowEstimateMs(), getLastRttMs());
    logSyncDecision(decision, roomId.value);
    return decision;
}

function applyControlToPlayer(): void {
    const target = playerRef.value;
    const roomState = playback.value;
    if (!target || !roomState) {
        logSyncSkipped(!target ? 'no-player' : 'no-room-state', roomId.value);
        return;
    }
    const decision = resolveSyncDecision(target, roomState);
    if (decision && decision.actions.length > 0) {
        target.applyActions(decision.actions);
    }
}

function onSnapshot(message: WireMessage): void {
    needsPassword.value = false;
    passwordInvalid.value = false;
    error.value = '';
    // Malformed rows are dropped here, so the page never reads a field of a null row.
    items.value = parseSnapshotItems(message);
    logSnapshotReceived(undefined, items.value.length, roomId.value);
    if (!joinLogged) {
        joinLogged = true;
        logRoomJoin('accepted', undefined, roomId.value);
    }
    void nextTick().then(() => applyControlToPlayer());
}

function onControl(message: WireMessage): void {
    const parsed = toRoomPlayback(message);
    if (!parsed) {
        return;
    }
    playback.value = parsed;
    applyControlToPlayer();
}

function onCapabilities(message: WireMessage): void {
    role.value = toRoomRole(message);
}

function onClock(message: WireMessage): void {
    const stamp = message.serverNowMs;
    if (typeof stamp === 'number') {
        observeServerNowMs(stamp);
    }
}

function onRoomError(message: WireMessage): void {
    const detail = message.message;
    error.value = typeof detail === 'string' && detail !== '' ? detail : 'Room error.';
}

// The room is gone or the viewer was removed: say so on the page (the
// socket does not reconnect after room:deleted).
function onRoomDeleted(): void {
    error.value = 'This room was deleted.';
}

function onRoomKicked(): void {
    error.value = 'You were removed from this room.';
}

function acceptPasswordJoin(reason: 'password_required' | 'invalid_password'): void {
    needsPassword.value = true;
    passwordInvalid.value = reason === 'invalid_password';
    error.value = '';
    logRoomJoin(reason, undefined, roomId.value);
}

function applyJoinRejection(reason: string): boolean {
    if (reason === 'password_required' || reason === 'invalid_password') {
        acceptPasswordJoin(reason);
        return true;
    }
    // Not live: the same deleted state as room:deleted. No retry.
    if (reason === 'room_not_found') {
        error.value = 'This room does not exist.';
        logRoomJoin('rejected', reason, roomId.value);
        return true;
    }
    return false;
}

function onJoinRejected(message: WireMessage): void {
    const marker = message.reason ?? message.code;
    const reason = typeof marker === 'string' ? marker : '';
    if (applyJoinRejection(reason)) {
        return;
    }
    logRoomJoin('rejected', reason === '' ? 'room-error' : reason, roomId.value);
    onRoomError(message);
}

function onPasswordSubmit(password: string): void {
    error.value = '';
    socket.retryJoin(password);
}

function sendPlayback(
    type: 'playback:play' | 'playback:pause' | 'playback:seek',
    positionMs?: number,
    inProgress = false,
): void {
    if (!canMutate.value) {
        return;
    }
    socket.send({
        roomId: roomId.value,
        type,
        ...(positionMs !== undefined
            ? { [type === 'playback:seek' ? 'targetMs' : 'currentTimeMs']: positionMs }
            : {}),
        ...(inProgress ? { inProgress: true } : {}),
    });
}

// playback:rate (the Speed row): owner or co-host only, like sendPlayback.
function sendRate(rate: number): void {
    if (!canMutate.value) {
        return;
    }
    socket.send(roomRateFrame(roomId.value, rate));
}

providePlaybackRights(canMutate);
providePlaybackRateSender(sendRate);

function onPlayerReady(): void {
    applyControlToPlayer();
}

// Loads the session, then connects as the viewer's identity. A failed load
// leaves the socket unconnected and shows the retry state.
async function connectSession(): Promise<void> {
    const me = await loadSession();
    if (me === null) {
        return;
    }
    if (me.userId === null) {
        const identity = ensureAnonymousIdentity();
        socket.connect({
            roomId: roomId.value,
            sessionKind: 'player',
            userId: identity.uid,
            userSecret: identity.secret,
        });
    } else {
        socket.connect({ roomId: roomId.value, sessionKind: 'player' });
    }
}

watch(currentSrc, async () => {
    await nextTick();
    applyControlToPlayer();
});

function registerSocketHandlers(): void {
    socket.onStatusChange = (status) => {
        connected.value = status === 'open';
    };
    socket.on('room:snapshot', onSnapshot);
    socket.on('room:control', onControl);
    socket.on('session:capabilities', onCapabilities);
    socket.on('session:clock', onClock);
    socket.on('room:error', onRoomError);
    socket.on('room:join:rejected', onJoinRejected);
    socket.on('room:deleted', onRoomDeleted);
    socket.on('room:kicked', onRoomKicked);
}

// Hash identity first (stripped from the address bar on read).
function connectWithHashIdentity(): boolean {
    const hash = readHashIdentity();
    if (hash.uid !== null && hash.secret !== null) {
        socket.connect({
            roomId: roomId.value,
            sessionKind: 'player',
            userId: hash.uid,
            userSecret: hash.secret,
        });
        return true;
    }
    return false;
}

onMounted(() => {
    registerSocketHandlers();
    // Without a hash, fall back to the room page's session/anonymous identity.
    if (connectWithHashIdentity()) {
        return;
    }
    void connectSession();
});

onBeforeUnmount(() => {
    socket.close();
});
</script>

<template>
    <main class="flex min-h-screen flex-col bg-background">
        <session-load-error v-if="sessionFailed" @retry="connectSession" />
        <join-password-prompt
            v-else-if="needsPassword"
            :invalid="passwordInvalid"
            @submit="onPasswordSubmit"
        />
        <p
            v-else-if="error !== ''"
            data-testid="room-error-message"
            class="p-2 text-center text-sm text-red-400"
        >
            {{ error }}
        </p>
        <p
            v-if="!connected && error === '' && !needsPassword && !sessionFailed"
            class="p-2 text-center text-sm text-muted-foreground"
        >
            Connecting to room...
        </p>
        <room-player
            v-if="currentSrc !== ''"
            ref="playerRef"
            class="flex-1"
            :src="currentSrc"
            :use-hls="isHls"
            :playback-rate="roomRate"
            :room-id="roomId"
            @ready="onPlayerReady"
            @local-play="sendPlayback('playback:play')"
            @local-pause="sendPlayback('playback:pause')"
            @local-seek="sendPlayback('playback:seek', Math.round($event * 1000))"
            @local-seek-progress="sendPlayback('playback:seek', Math.round($event * 1000), true)"
        />
        <div v-else-if="connected" class="player-empty">Nothing queued yet.</div>
    </main>
</template>

<style scoped>
@reference "@bakawatch/ui/style.css";

.player-empty {
    @apply flex flex-1 items-center justify-center text-sm text-muted-foreground;
}
</style>
