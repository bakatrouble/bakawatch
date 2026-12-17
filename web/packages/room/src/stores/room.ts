// ClientRoomState: the room page's client state as a Pinia store. The state
// lives in ./room-state; the snapshot, control and presence frame handlers in
// ./room-snapshot and ./room-control (presence batches sit with control).
// Getters and actions stay here. The player-sync math stays in src/player/
// and is only called from here. Presence parsing helpers live in
// ./room-presence, local-source and seek-preview helpers in their own
// sibling modules.

import { emptyControlClock } from '@bakawatch/core/stores/control-clock.ts';
import { advanceTargetForEnded } from '@bakawatch/player/advance.ts';
import type { RoomPlayerApi } from '@bakawatch/player/components/RoomPlayer.vue';
import { playerLog } from '@bakawatch/player/playerLog.ts';
import { getLastRttMs, serverNowEstimateMs } from '@bakawatch/player/server-clock.ts';
import {
    DEFAULT_SPONSOR_SETTINGS,
    type SponsorMark,
    visibleSponsorMarks,
} from '@bakawatch/player/sponsorblock.ts';
import { type RoomPlayback, decideSyncAction } from '@bakawatch/player/sync.ts';
import type { PlaylistSnapshotItem } from '@bakawatch/playlist/composables/usePlaylist.ts';
import { logSyncDecision, logSyncSkipped } from '@bakawatch/shared/telemetry/events.ts';
import { defineStore } from 'pinia';
import { computed } from 'vue';

import { createControlEvents } from './room-control';
import { buildLocalSource, isHlsSource } from './room-local-source';
import { buildPresenceUsers } from './room-presence';
import { useSeekPreview } from './room-seek-preview';
import { createSnapshotEvents } from './room-snapshot';
import { type RoomClock, type RoomState, createRoomState } from './room-state';

export type { PresenceUser } from './room-presence';

type LocalPlaybackState = NonNullable<ReturnType<RoomPlayerApi['getLocalState']>>;

function applySyncDecision(input: {
    local: LocalPlaybackState;
    player: RoomPlayerApi;
    room: string | undefined;
    roomState: RoomPlayback;
}): void {
    const { local, player, room, roomState } = input;
    const decision = decideSyncAction(local, roomState, serverNowEstimateMs(), getLastRttMs());
    logSyncDecision(decision, room);
    if (decision.actions.length > 0) {
        playerLog('sync', 'decide', { actions: decision.actions, local, room: roomState });
        player.applyActions(decision.actions);
    }
}
// Playlist rows for the panel: live snapshot first, the room shell
// items only until the first snapshot arrives. The playlist is a queue: its
// head is the item playing now.
function createRoomGetters(state: RoomState) {
    const panelItems = computed<PlaylistSnapshotItem[]>(() => {
        if (state.snapshotItems.value) {
            return state.snapshotItems.value;
        }
        return state.fallbackItems.value;
    });

    const currentItem = computed<PlaylistSnapshotItem | null>(
        () => state.snapshotItems.value?.[0] ?? null,
    );

    const currentName = computed(
        () => currentItem.value?.name ?? state.fallbackItems.value[0]?.name ?? 'Nothing queued',
    );

    // Queue advance: the current item's id when end-of-media
    // should advance the queue (a next item exists), else null. The room page
    // passes it to the player as `advance-on-ended`.
    const advanceOnEndedId = computed<string | null>(() => {
        const items = state.snapshotItems.value;
        if (!items) {
            return null;
        }
        return advanceTargetForEnded(items, currentItem.value?.id ?? '');
    });

    const currentSrc = computed(() => {
        const item = currentItem.value;
        if (!item) {
            return '';
        }
        const playable = item.playableUrl ?? item.sourceUrl;
        if (typeof playable !== 'string' || playable === '') {
            return '';
        }
        const built = buildLocalSource(playable, state.viewerCapability.value);
        return typeof built === 'string' ? built : '';
    });

    const presenceLoaded = computed(() => state.presenceEntries.value !== null);
    const presenceUsers = computed(() =>
        buildPresenceUsers(
            state.presenceEntries.value ?? [],
            state.participantInfo.value,
            state.selfUid.value,
        ),
    );

    const isHls = computed(() => isHlsSource(currentSrc.value));
    const roomRate = computed(() => state.playback.value?.playbackRate ?? 1);

    // Overlay marks of the current item under the room's settings: none when
    // SponsorBlock is off, none in a category set to off.
    const sponsorMarks = computed<SponsorMark[]>(() =>
        visibleSponsorMarks(currentItem.value?.sponsorSegments ?? [], state.sponsorSettings.value),
    );

    return {
        advanceOnEndedId,
        currentItem,
        currentName,
        currentSrc,
        isHls,
        panelItems,
        presenceLoaded,
        presenceUsers,
        roomRate,
        sponsorMarks,
    };
}

function createRoomActions(input: {
    clock: RoomClock;
    seek: ReturnType<typeof useSeekPreview>;
    state: RoomState;
}) {
    const { clock, seek, state } = input;

    function applyToPlayer(player: RoomPlayerApi | null): void {
        const roomState = state.playback.value;
        const room = state.activeRoomId.value ?? undefined;
        if (!player || !roomState) {
            return;
        }
        const local = player.getLocalState();
        if (!local) {
            logSyncSkipped('no-local-state', room);
            return;
        }
        applySyncDecision({ local, player, room, roomState });
    }

    // Call when the page opens (or navigates to) a room: stale state from
    // the previous room is dropped so mounts never share it.
    function ensureRoom(roomId: string): void {
        if (state.activeRoomId.value !== roomId) {
            resetRoom();
            state.activeRoomId.value = roomId;
        }
    }

    function resetContentState(): void {
        state.snapshotItems.value = null;
        state.actionLogEntries.value = [];
        state.playback.value = null;
        state.youtubeIframe.value = false;
        state.youtubeIframeOverride.value = null;
        state.displayName.value = null;
        state.sponsorSettings.value = DEFAULT_SPONSOR_SETTINGS;
        state.sponsor.value = null;
    }

    function resetViewerState(): void {
        state.presenceEntries.value = null;
        state.participantInfo.value = new Map();
        seek.clearSeekPreview();
        state.seekerNames.value = new Map();
        state.selfUid.value = null;
        state.fallbackItems.value = [];
        state.viewerCapability.value = null;
    }

    function resetRoom(): void {
        state.activeRoomId.value = null;
        clock.joinLoggedFor = null;
        clock.controlClock = emptyControlClock();
        resetContentState();
        resetViewerState();
    }

    // The room moved to a new slug on the same instance: its state stays and
    // only the id it is filed under follows, so ensureRoom does not reset it.
    function renameRoom(roomId: string): void {
        state.activeRoomId.value = roomId;
    }

    function setFallbackItems(items: PlaylistSnapshotItem[]): void {
        state.fallbackItems.value = items;
    }

    function setSelfUid(uid: string | null): void {
        state.selfUid.value = uid;
    }

    function onPlayerReady(player: RoomPlayerApi | null): void {
        applyToPlayer(player);
    }

    return {
        applyToPlayer,
        ensureRoom,
        onPlayerReady,
        renameRoom,
        resetRoom,
        setFallbackItems,
        setSelfUid,
    };
}
export const useRoomStore = defineStore('room', () => {
    const { clock, ...state } = createRoomState();
    const seek = useSeekPreview();
    const actions = createRoomActions({ clock, seek, state });
    const getters = createRoomGetters(state);
    const snapshot = createSnapshotEvents({ clock, state });
    const control = createControlEvents({ actions, clock, seek, state });
    return {
        ...control,
        ...getters,
        ...actions,
        ...snapshot,
        ...state,
        seekPreview: seek.seekPreview,
        seekPreviewText: seek.seekPreviewText,
    };
});
