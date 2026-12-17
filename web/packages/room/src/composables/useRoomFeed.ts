// Room live feed: thin facade over ClientRoomState.
// Owns no state itself; it binds the page's player/self/fallback getters
// to the room store and keeps the original return shape so Room.vue and
// RoomPresence.vue stay unchanged. State, getters and handlers live in
// src/stores/room.ts (+ ./room-presence.ts).

import type { WireMessage } from '@bakawatch/api/realtime/ws.ts';
import type { RoomPlayerApi } from '@bakawatch/player/components/RoomPlayer.vue';
import { observeServerNowMs } from '@bakawatch/player/server-clock.ts';
import { useRemotePointers } from '@bakawatch/player/stores/room-pointers.ts';
import type { PlaylistSnapshotItem } from '@bakawatch/playlist/composables/usePlaylist.ts';
import { storeToRefs } from 'pinia';
import { nextTick, onBeforeUnmount, watch } from 'vue';

import { useRoomStore } from '../stores/room';

export type { PresenceUser } from '../stores/room';

type RoomStore = ReturnType<typeof useRoomStore>;

// ClientRoomState lifetime: reset when the room changes so no
// snapshot/presence leaks across rooms, and on unmount so a remount
// never sees stale state.
function bindRoomLifecycle(store: RoomStore, getRoomId?: () => string): void {
    if (!getRoomId) {
        return;
    }
    watch(getRoomId, (id) => store.ensureRoom(id), { immediate: true });
    onBeforeUnmount(() => store.resetRoom());
}

interface StoreWatchersOptions {
    getFallbackItems: () => PlaylistSnapshotItem[];
    getPlayer: () => RoomPlayerApi | null;
    getSelfUid: () => string | null;
    store: RoomStore;
}

function bindStoreWatchers(options: StoreWatchersOptions): void {
    const { getFallbackItems, getPlayer, getSelfUid, store } = options;
    watch(
        () => getSelfUid(),
        (uid) => store.setSelfUid(uid),
        { immediate: true },
    );
    watch(getFallbackItems, (items) => store.setFallbackItems(items), { immediate: true });

    watch(
        () => store.currentSrc,
        async () => {
            await nextTick();
            store.applyToPlayer(getPlayer());
        },
    );
}

interface HandlersOptions extends StoreWatchersOptions {
    remotePointers: ReturnType<typeof useRemotePointers>;
}

function createHandlers(options: HandlersOptions) {
    const { getFallbackItems, getPlayer, getSelfUid, remotePointers, store } = options;

    function onSnapshot(
        message: Parameters<typeof store.onSnapshot>[0],
        joinReply: Parameters<typeof store.onSnapshot>[1],
    ): string | null {
        store.setSelfUid(getSelfUid());
        store.setFallbackItems(getFallbackItems());
        return store.onSnapshot(message, joinReply);
    }

    function onControl(message: Parameters<typeof store.onControl>[0]): void {
        store.setSelfUid(getSelfUid());
        store.onControl(message, getPlayer());
        remotePointers.set(message.pointers);
    }

    function onPresence(message: Parameters<typeof store.onPresence>[0]): void {
        store.onPresence(message);
    }

    function onCapabilities(message: Parameters<typeof store.onCapabilities>[0]): void {
        store.onCapabilities(message);
    }

    // Session clock ticks (one per server ping, about every 20 s) blend the
    // client estimate of server time;
    // handled here with the other S2C frames so the page stays declarative.
    // Each tick also re-checks this viewer against the room's playback state, so a
    // play/pause or drift that was missed is corrected within about a second rather
    // than at the next room:control.
    function onClock(message: WireMessage): void {
        const stamp = message.serverNowMs;
        if (typeof stamp === 'number') {
            observeServerNowMs(stamp);
        }
        store.applyToPlayer(getPlayer());
    }

    function onPlayerReady(): void {
        store.onPlayerReady(getPlayer());
    }

    return { onCapabilities, onClock, onControl, onPlayerReady, onPresence, onSnapshot };
}

export function useRoomFeed(
    getPlayer: () => RoomPlayerApi | null,
    getSelfUid: () => string | null,
    getFallbackItems: () => PlaylistSnapshotItem[],
    getRoomId?: () => string,
) {
    const store = useRoomStore();

    bindRoomLifecycle(store, getRoomId);
    bindStoreWatchers({ getFallbackItems, getPlayer, getSelfUid, store });

    const {
        panelItems,
        currentItem,
        currentName,
        advanceOnEndedId,
        currentSrc,
        isHls,
        roomRate,
        playback,
        youtubeIframe,
        presenceLoaded,
        presenceUsers,
        seekPreviewText,
        sponsor,
        sponsorMarks,
        selfUid,
        seekerNames,
    } = storeToRefs(store);
    // Other viewers' shared pointers, fed from room:control (see room-pointers).
    const remotePointers = useRemotePointers(selfUid, seekerNames);
    const handlers = createHandlers({
        getFallbackItems,
        getPlayer,
        getSelfUid,
        remotePointers,
        store,
    });

    return {
        ...handlers,
        advanceOnEndedId,
        currentItem,
        currentName,
        currentSrc,
        isHls,
        panelItems,
        playback,
        presenceLoaded,
        presenceUsers,
        remotePointers: remotePointers.views,
        roomRate,
        seekPreviewText,
        sponsor,
        sponsorMarks,
        youtubeIframe,
    };
}
