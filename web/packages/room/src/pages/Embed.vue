<script setup lang="ts">
import type { RoomRole } from '@bakawatch/api/realtime/wire-types.ts';
import {
    RoomSocket,
    type WireMessage,
    ensureAnonymousIdentity,
} from '@bakawatch/api/realtime/ws.ts';
import SessionLoadError from '@bakawatch/common/components/SessionLoadError.vue';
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
import MediaUnsupportedView from '@bakawatch/playlist/components/MediaUnsupportedView.vue';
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

interface EmbedItem {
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
useRoomRename({ routeName: 'embed', router, socket });

const error = ref('');
const connected = ref(false);
const mediaUnsupported = ref(false);
// Join-password gate: set when room:join is rejected
// with password_required / invalid_password; submit resends room:join
// with joinPassword through socket.retryJoin (same identity).
const needsPassword = ref(false);
const passwordInvalid = ref(false);
const items = ref<EmbedItem[] | null>(null);
const playback = ref<RoomPlayback | null>(null);
const role = ref<RoomRole | null>(null);
const selfUid = ref<string | null>(null);
const playerRef = ref<RoomPlayerApi | null>(null);
let joinLogged = false;

const roomId = computed(() =>
    Array.isArray(route.params.id) ? (route.params.id[0] ?? '') : (route.params.id ?? ''),
);

const seedMediaUrl = computed(() => {
    const raw = route.query.media;
    return typeof raw === 'string' && raw !== '' ? raw : null;
});

const canMutate = computed(() => role.value === 'owner' || role.value === 'cohost');

const currentItem = computed<EmbedItem | null>(() => {
    const list = items.value;
    if (!list || list.length === 0) {
        return null;
    }
    return list[0] ?? null;
});

const currentSrc = computed(() => {
    const item = currentItem.value;
    if (!item) {
        return '';
    }
    const url = item.playableUrl ?? item.sourceUrl;
    return typeof url === 'string' ? url : '';
});

const isHls = computed(() => isHlsSource(currentSrc.value));
const roomRate = computed(() => playback.value?.playbackRate ?? 1);

type PlayerLocalState = NonNullable<ReturnType<RoomPlayerApi['getLocalState']>>;

function applyDecision(
    target: RoomPlayerApi,
    local: PlayerLocalState,
    roomState: RoomPlayback,
): void {
    const decision = decideSyncAction(local, roomState, serverNowEstimateMs(), getLastRttMs());
    logSyncDecision(decision, roomId.value);
    if (decision.actions.length > 0) {
        target.applyActions(decision.actions);
    }
}

function applyControlToPlayer(): void {
    const target = playerRef.value;
    const roomState = playback.value;
    if (!target || !roomState) {
        logSyncSkipped(!target ? 'no-player' : 'no-room-state', roomId.value);
        return;
    }
    const local = target.getLocalState();
    if (!local) {
        logSyncSkipped('no-local-state', roomId.value);
        return;
    }
    applyDecision(target, local, roomState);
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

function applyMediaUnsupported(reason: string): boolean {
    if (reason !== 'media_unsupported' && reason !== 'media_url_unsupported') {
        return false;
    }
    mediaUnsupported.value = true;
    logRoomJoin('rejected', reason, roomId.value);
    return true;
}

function applyPasswordGate(reason: string): boolean {
    if (reason !== 'password_required' && reason !== 'invalid_password') {
        return false;
    }
    needsPassword.value = true;
    passwordInvalid.value = reason === 'invalid_password';
    error.value = '';
    logRoomJoin(reason, undefined, roomId.value);
    return true;
}

function applyRoomMissing(reason: string): boolean {
    if (reason !== 'room_not_found') {
        return false;
    }
    error.value = 'This room does not exist.';
    logRoomJoin('rejected', reason, roomId.value);
    return true;
}

function applyRejection(reason: string): boolean {
    if (applyMediaUnsupported(reason)) {
        return true;
    }
    if (applyPasswordGate(reason)) {
        return true;
    }
    if (applyRoomMissing(reason)) {
        return true;
    }
    logRoomJoin('rejected', reason === '' ? 'room-error' : reason, roomId.value);
    return false;
}

// Join refusals: unsupported media, the password gate, or a room that is not
// live (the same deleted state as room:deleted, no retry).
function onJoinRejected(message: WireMessage): void {
    const marker = message.reason ?? message.code;
    const reason = typeof marker === 'string' ? marker : '';
    if (applyRejection(reason)) {
        return;
    }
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
        selfUid.value = identity.uid;
        socket.connect({
            roomId: roomId.value,
            sessionKind: 'embed',
            userId: identity.uid,
            userSecret: identity.secret,
        });
    } else {
        selfUid.value = me.userId;
        socket.connect({ roomId: roomId.value, sessionKind: 'embed' });
    }
}

watch(currentSrc, async () => {
    await nextTick();
    applyControlToPlayer();
});

onMounted(() => {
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
    void connectSession();
});

onBeforeUnmount(() => {
    socket.close();
});
</script>

<template>
    <media-unsupported-view v-if="mediaUnsupported" :room-id="roomId" :media-url="seedMediaUrl" />
    <main v-else class="flex min-h-screen flex-col bg-background">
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
        <div v-else-if="connected" class="embed-empty">Nothing queued yet.</div>
    </main>
</template>

<style scoped>
@reference "@bakawatch/ui/style.css";

.embed-empty {
    @apply flex flex-1 items-center justify-center text-sm text-muted-foreground;
}
</style>
