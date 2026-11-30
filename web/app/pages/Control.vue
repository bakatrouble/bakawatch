<script setup lang="ts">
    import { useIntervalFn } from '@vueuse/core';
    import { computed, onBeforeUnmount, onMounted, ref } from 'vue';
    import { useRoute } from 'vue-router';
    import SessionLoadError from '../components/common/SessionLoadError.vue';
    import ControlPanel from '../components/room/ControlPanel.vue';
    import { useConnectionToast } from '../composables/useConnectionToast';
    import { readHashIdentity } from '../composables/useHashIdentity';
    import { useRoomToast } from '../composables/useRoomToast';
    import { useSession } from '../composables/useSession';
    import { useSessionLoad } from '../composables/useSessionLoad';
    import { expectedTimeSec } from '../player/playback-sync';
    import { observeServerNowMs, serverNowEstimateMs } from '../player/server-clock';
    import { type RoomPlayback, toRoomPlayback, toRoomRole } from '../player/sync';
    import type { RoomRole } from '../realtime/wire-types';
    import { ensureAnonymousIdentity, RoomSocket, type WireMessage } from '../realtime/ws';
    import { logRoomJoin, logSnapshotReceived } from '../telemetry/events';

    const route = useRoute();
    const { fetchMe } = useSession();
    const { failed: sessionFailed, load: loadSession } = useSessionLoad(fetchMe);
    const socket = new RoomSocket();
    const toasts = useRoomToast();
    const connectionToast = useConnectionToast();

    const playback = ref<RoomPlayback | null>(null);
    const role = ref<RoomRole | null>(null);
    const currentName = ref('Nothing queued');
    const notice = ref('');
    const nowMs = ref(Date.now());
    let joinLogged = false;

    // Display tick: same start point (onMounted) and period (500 ms) as the
    // previous setInterval.
    const { pause: pauseTick, resume: resumeTick } = useIntervalFn(
        () => {
            nowMs.value = Date.now();
        },
        500,
        { immediate: false },
    );

    const roomId = computed(() =>
        Array.isArray(route.params.id) ? (route.params.id[0] ?? '') : (route.params.id ?? ''),
    );

    // Mutations leave this surface only for owner/co-host identities.
    const canMutate = computed(() => role.value === 'owner' || role.value === 'cohost');

    // Room clock rendered as of the last display tick, so the readout advances
    // while playing without waiting for the next room:control frame.
    const positionSec = computed(() => {
        const state = playback.value;
        if (!state) {
            return 0;
        }
        const atMs = serverNowEstimateMs() - (Date.now() - nowMs.value);
        return Math.max(
            0,
            expectedTimeSec(
                {
                    paused: state.paused,
                    playbackRate: state.playbackRate,
                    timelineAnchorMs: state.positionSec * 1000,
                    serverNowMs: state.serverNowMs,
                },
                atMs,
            ),
        );
    });

    const paused = computed(() => playback.value?.paused ?? true);
    const rate = computed(() => playback.value?.playbackRate ?? 1);

    function onSnapshot(message: WireMessage): void {
        const raw = message.playlist;
        const list = Array.isArray(raw) ? (raw as { name?: unknown }[]) : [];
        const item = list[0] ?? null;
        const name = item?.name;
        currentName.value = typeof name === 'string' && name !== '' ? name : 'Nothing queued';
        logSnapshotReceived(undefined, list.length, roomId.value);
        if (!joinLogged) {
            joinLogged = true;
            logRoomJoin('accepted', undefined, roomId.value);
        }
    }

    function onControl(message: WireMessage): void {
        const parsed = toRoomPlayback(message);
        if (!parsed) {
            return;
        }
        playback.value = parsed;
    }

    // The room is gone or the viewer was removed: say so on the page (the
    // socket does not reconnect after room:deleted).
    function onRoomDeleted(): void {
        notice.value = 'This room was deleted.';
    }

    function onRoomKicked(): void {
        notice.value = 'You were removed from this room.';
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
                userId: identity.uid,
                userSecret: identity.secret,
                sessionKind: 'control',
            });
        } else {
            socket.connect({ roomId: roomId.value, sessionKind: 'control' });
        }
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
        toasts.error(
            'Room error',
            typeof detail === 'string' && detail !== '' ? detail : 'Room error.',
        );
    }

    function onJoinRejected(message: WireMessage): void {
        const marker = message.reason ?? message.code;
        const reason = typeof marker === 'string' && marker !== '' ? marker : 'rejected';
        logRoomJoin('rejected', reason, roomId.value);
        // Not live: the same deleted state as room:deleted. No retry.
        if (reason === 'room_not_found') {
            notice.value = 'This room does not exist.';
            return;
        }
        onRoomError(message);
    }

    function currentMs(): number {
        return Math.max(0, Math.round(positionSec.value * 1000));
    }

    function sendPlay(): void {
        if (!canMutate.value) {
            return;
        }
        socket.send({ type: 'playback:play', roomId: roomId.value, currentTimeMs: currentMs() });
    }

    function sendPause(): void {
        if (!canMutate.value) {
            return;
        }
        socket.send({ type: 'playback:pause', roomId: roomId.value, currentTimeMs: currentMs() });
    }

    function sendSeekBy(deltaSec: number): void {
        if (!canMutate.value) {
            return;
        }
        socket.send({
            type: 'playback:seek',
            roomId: roomId.value,
            targetMs: Math.max(0, currentMs() + Math.round(deltaSec * 1000)),
        });
    }

    function sendRate(value: number): void {
        if (!canMutate.value) {
            return;
        }
        socket.send({
            type: 'playback:rate',
            roomId: roomId.value,
            playbackRate: Math.min(3, Math.max(0.25, value)),
        });
    }

    onMounted(() => {
        socket.onStatusChange = (status) => {
            connectionToast.onStatus(status);
        };
        socket.on('room:snapshot', onSnapshot);
        socket.on('room:control', onControl);
        socket.on('session:capabilities', onCapabilities);
        socket.on('session:clock', onClock);
        socket.on('room:error', onRoomError);
        socket.on('room:join:rejected', onJoinRejected);
        socket.on('room:deleted', onRoomDeleted);
        socket.on('room:kicked', onRoomKicked);
        resumeTick();
        // Hash identity first (stripped from the address bar on read); without a
        // hash fall back to the room page's session/anonymous identity.
        const hash = readHashIdentity();
        if (hash.uid !== null && hash.secret !== null) {
            socket.connect({
                roomId: roomId.value,
                userId: hash.uid,
                userSecret: hash.secret,
                sessionKind: 'control',
            });
            return;
        }
        void connectSession();
    });

    onBeforeUnmount(() => {
        pauseTick();
        connectionToast.dispose();
        toasts.dispose();
        socket.close();
    });
</script>

<template>
    <main class="control-page">
        <session-load-error v-if="sessionFailed" @retry="connectSession" />
        <header class="flex items-center justify-between gap-2">
            <div class="min-w-0">
                <p class="text-xs text-gray-500">Controlling room</p>
                <h1 class="truncate text-base font-semibold text-white">{{ roomId }}</h1>
                <p class="truncate text-xs text-gray-400">{{ currentName }}</p>
            </div>
            <p v-if="!canMutate" class="control-page-viewonly">View-only</p>
        </header>
        <p
            v-if="notice !== ''"
            role="alert"
            data-testid="room-error-message"
            class="text-sm text-red-400"
        >
            {{ notice }}
        </p>
        <control-panel
            :paused="paused"
            :position-sec="positionSec"
            :playback-rate="rate"
            :can-mutate="canMutate"
            @play="sendPlay"
            @pause="sendPause"
            @seek-by="sendSeekBy"
            @rate="sendRate"
        />
    </main>
</template>

<style scoped>
    @reference "../style.css";

    .control-page {
        @apply mx-auto flex min-h-screen max-w-md flex-col gap-4 bg-black p-4;
    }

    .control-page-viewonly {
        @apply shrink-0 rounded bg-gray-700 px-2 py-1 text-xs font-semibold text-gray-200;
    }
</style>
