// Room live feed: thin facade over ClientRoomState.
// Owns no state itself; it binds the page's player/self/fallback getters
// to the room store and keeps the original return shape so Room.vue and
// RoomPresence.vue stay unchanged. State, getters and handlers live in
// src/stores/room.ts (+ ./room-presence.ts).

import { storeToRefs } from 'pinia';
import { nextTick, onBeforeUnmount, watch } from 'vue';
import type { RoomPlayerApi } from '../components/player/RoomPlayer.vue';
import { observeServerNowMs } from '../player/server-clock';
import type { WireMessage } from '../realtime/ws';
import { type PresenceUser, useRoomStore } from '../stores/room';
import { useRemotePointers } from '../stores/room-pointers';
import type { PlaylistSnapshotItem } from './usePlaylist';

export type { PresenceUser };

export function useRoomFeed(
    getPlayer: () => RoomPlayerApi | null,
    getSelfUid: () => string | null,
    getFallbackItems: () => PlaylistSnapshotItem[],
    getRoomId?: () => string,
) {
    const store = useRoomStore();

    // ClientRoomState lifetime: reset when the room changes so no
    // snapshot/presence leaks across rooms, and on unmount so a remount
    // never sees stale state.
    if (getRoomId) {
        watch(getRoomId, (id) => store.ensureRoom(id), { immediate: true });
        onBeforeUnmount(() => store.resetRoom());
    }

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
        presenceCount,
        presenceLines,
        presenceUsers,
        seekPreviewText,
        sponsor,
        sponsorMarks,
        selfUid,
        seekerNames,
    } = storeToRefs(store);
    // Other viewers' shared pointers, fed from room:control (see room-pointers).
    const remotePointers = useRemotePointers(selfUid, seekerNames);

    return {
        panelItems,
        currentItem,
        currentName,
        advanceOnEndedId,
        currentSrc,
        isHls,
        roomRate,
        playback,
        youtubeIframe,
        presenceCount,
        presenceLines,
        presenceUsers,
        seekPreviewText,
        remotePointers: remotePointers.views,
        sponsor,
        sponsorMarks,
        onSnapshot,
        onControl,
        onPresence,
        onCapabilities,
        onClock,
        onPlayerReady,
    };
}
