// ClientRoomState: the room page's client state as a Pinia
// store. Snapshot/control/presence handlers live here as actions; the
// player-sync math stays in src/player/ and is only called from here.
// Presence parsing helpers live in ./room-presence, local-source and
// seek-preview helpers in their own sibling modules.

import type { PresenceBatchBody, PresenceEntry } from '@bakawatch/api/realtime/wire-types.ts';
import type { WireMessage } from '@bakawatch/api/realtime/ws.ts';
import {
    type ControlClock,
    acceptJoinReply,
    advanceControlClock,
    emptyControlClock,
    isStaleControl,
} from '@bakawatch/core/stores/control-clock.ts';
import { advanceTargetForEnded } from '@bakawatch/player/advance.ts';
import type { RoomPlayerApi } from '@bakawatch/player/components/RoomPlayer.vue';
import { isRemoteSeekActive } from '@bakawatch/player/playback-sync.ts';
import { playerLog } from '@bakawatch/player/playerLog.ts';
import { getLastRttMs, serverNowEstimateMs } from '@bakawatch/player/server-clock.ts';
import {
    DEFAULT_SPONSOR_SETTINGS,
    type SponsorBlockSettings,
    type SponsorMark,
    type SponsorPlaybackView,
    parseSponsorPlayback,
    parseSponsorSettings,
    visibleSponsorMarks,
} from '@bakawatch/player/sponsorblock.ts';
import {
    type RoomPlayback,
    decideSyncAction,
    toRoomPlayback,
    toSeekPreview,
} from '@bakawatch/player/sync.ts';
import {
    type PlaylistSnapshotItem,
    parseSnapshotItems,
    snapshotDisplayNames,
    unwrapPayload,
} from '@bakawatch/playlist/composables/usePlaylist.ts';
import {
    logRoomJoin,
    logSnapshotReceived,
    logSyncDecision,
    logSyncSkipped,
} from '@bakawatch/shared/telemetry/events.ts';
import { defineStore } from 'pinia';
import { computed, ref } from 'vue';

import { type ActionLogEntry, parseActionLog } from '../composables/actionLogParse';
import {
    type ViewerCapability,
    buildLocalSource,
    isHlsSource,
    parseViewerCapability,
} from './room-local-source';
import { type ParticipantInfo, buildPresenceUsers, readParticipants } from './room-presence';
import { useSeekPreview } from './room-seek-preview';

export type { PresenceUser } from './room-presence';

// Mutable, non-reactive values the room handlers keep: the control clock and
// the room the accepted-join log was last emitted for.
interface RoomClock {
    controlClock: ControlClock;
    joinLoggedFor: string | null;
}

type LocalPlaybackState = NonNullable<ReturnType<RoomPlayerApi['getLocalState']>>;
type SeekPreview = NonNullable<ReturnType<typeof toSeekPreview>>;

/** The snapshot frame's room id, when it names one. */
function snapshotRoomIdOf(frame: WireMessage): string | null {
    const id = frame.roomId;
    return typeof id === 'string' && id !== '' ? id : null;
}

// A snapshot older than the state already applied (a late frame from another
// node) must not roll the playlist back. A join reply of a recreated room
// names another instance and replaces the clock.
function nextClock(
    current: ControlClock,
    frame: WireMessage,
    joinReply: boolean,
): ControlClock | null {
    if (joinReply) {
        return acceptJoinReply(current, frame);
    }
    if (isStaleControl(current, frame)) {
        return null;
    }
    return advanceControlClock(current, frame);
}

// Blank or missing display names fall back to the slug.
function displayNameOf(frame: WireMessage): string | null {
    return typeof frame.displayName === 'string' && frame.displayName.trim() !== ''
        ? frame.displayName
        : null;
}

// An explicit `active: false` on a frame without a preview clears the overlay.
function isSeekPreviewCleared(message: WireMessage): boolean {
    const raw =
        message.seekPreview !== null && typeof message.seekPreview === 'object'
            ? (message.seekPreview as Record<string, unknown>)
            : null;
    return raw?.active === false;
}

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

// The reactive state, created away from the handlers so each stays a short
// list (the same split as the device-prefs store).
function createRoomState() {
    const activeRoomId = ref<string | null>(null),
        actionLogEntries = ref<ActionLogEntry[]>([]),
        displayName = ref<string | null>(null),
        fallbackItems = ref<PlaylistSnapshotItem[]>([]),
        participantInfo = ref<ParticipantInfo>(new Map()),
        playback = ref<RoomPlayback | null>(null),
        // Null until this room's first presence batch: "no batch yet" is not "no viewers".
        presenceEntries = ref<PresenceEntry[] | null>(null),
        seekerNames = ref(new Map<string, string>()),
        selfUid = ref<string | null>(null),
        snapshotItems = ref<PlaylistSnapshotItem[] | null>(null),
        sponsor = ref<SponsorPlaybackView | null>(null),
        sponsorSettings = ref<SponsorBlockSettings>(DEFAULT_SPONSOR_SETTINGS),
        viewerCapability = ref<ViewerCapability | null>(null),
        youtubeIframe = ref(false),
        youtubeIframeOverride = ref<boolean | null>(null);
    const clock: RoomClock = { controlClock: emptyControlClock(), joinLoggedFor: null };
    return {
        actionLogEntries,
        activeRoomId,
        clock,
        displayName,
        fallbackItems,
        participantInfo,
        playback,
        presenceEntries,
        seekerNames,
        selfUid,
        snapshotItems,
        sponsor,
        sponsorSettings,
        viewerCapability,
        youtubeIframe,
        youtubeIframeOverride,
    };
}

type RoomState = Omit<ReturnType<typeof createRoomState>, 'clock'>;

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

// Snapshot handling: one frame may be a join reply (which can replace the
// clock) or a late frame from another node (which is dropped).
function createSnapshotEvents(input: { clock: RoomClock; state: RoomState }) {
    const { clock, state } = input;

    function logStaleSnapshot(frame: WireMessage): void {
        playerLog('control', 'snapshot-stale-dropped', {
            applied: clock.controlClock,
            instanceId: frame.instanceId,
            revision: frame.revision,
        });
    }

    function applySnapshotItems(frame: WireMessage, items: PlaylistSnapshotItem[]): void {
        state.snapshotItems.value = items;
        state.actionLogEntries.value = parseActionLog(frame);
        state.seekerNames.value = snapshotDisplayNames(frame);
        state.participantInfo.value = readParticipants(frame);
    }

    function applySnapshotFields(frame: WireMessage): void {
        if (typeof frame.youtubeIframe === 'boolean') {
            state.youtubeIframe.value = frame.youtubeIframe;
        }
        if (
            frame.youtubeIframeOverride === null ||
            typeof frame.youtubeIframeOverride === 'boolean'
        ) {
            state.youtubeIframeOverride.value = frame.youtubeIframeOverride;
        }
        state.displayName.value = displayNameOf(frame);
        state.sponsorSettings.value =
            parseSponsorSettings(frame.sponsorBlock) ?? DEFAULT_SPONSOR_SETTINGS;
        state.sponsor.value = parseSponsorPlayback(frame.sponsor);
    }

    function logReceivedSnapshot(items: PlaylistSnapshotItem[]): void {
        logSnapshotReceived(
            state.participantInfo.value.size,
            items.length,
            state.activeRoomId.value ?? undefined,
        );
        if (clock.joinLoggedFor !== state.activeRoomId.value) {
            clock.joinLoggedFor = state.activeRoomId.value;
            logRoomJoin('accepted', undefined, state.activeRoomId.value ?? undefined);
        }
    }

    function applySnapshot(frame: WireMessage): void {
        const items = parseSnapshotItems(frame);
        applySnapshotItems(frame, items);
        applySnapshotFields(frame);
        logReceivedSnapshot(items);
    }

    // The first snapshot per room logs the accepted join plus counts; every
    // snapshot logs counts. The snapshot room id is returned so the page can
    // adopt a server-generated slug after a random create.
    function onSnapshot(message: WireMessage, joinReply: boolean): string | null {
        const frame = unwrapPayload(message);
        const snapshotRoomId = snapshotRoomIdOf(frame);
        const next = nextClock(clock.controlClock, frame, joinReply);
        if (next === null) {
            logStaleSnapshot(frame);
            return snapshotRoomId;
        }
        clock.controlClock = next;
        applySnapshot(frame);
        return snapshotRoomId;
    }

    return { onSnapshot };
}

// Control and session frames: playback corrections, presence batches and the
// viewer capability used for local-file playback.
function createControlEvents(input: {
    actions: ReturnType<typeof createRoomActions>;
    clock: RoomClock;
    seek: ReturnType<typeof useSeekPreview>;
    state: RoomState;
}) {
    const { actions, clock, seek, state } = input;

    function logStaleControl(message: WireMessage): void {
        playerLog('control', 'stale-dropped', {
            applied: clock.controlClock,
            generation: message.generation,
            instanceId: message.instanceId,
            revision: message.revision,
        });
    }

    // Only another viewer's fresh preview shows; our own echo and stale
    // previews never reach the overlay.
    function showRemotePreview(preview: SeekPreview): void {
        if (!isRemoteSeekActive(preview, state.selfUid.value)) {
            return;
        }
        const name =
            (preview.userId !== null && state.seekerNames.value.get(preview.userId)) ||
            preview.userId ||
            'Someone';
        seek.showSeekPreview({ name, targetMs: preview.targetMs, userId: preview.userId ?? '' });
    }

    // No active preview in this frame: an explicit `active: false` clears the
    // overlay, other frames leave it to the 5 s timer.
    function applySeekPreview(message: WireMessage): void {
        const preview = toSeekPreview(message);
        if (preview) {
            showRemotePreview(preview);
            return;
        }
        if (isSeekPreviewCleared(message)) {
            seek.clearSeekPreview();
        }
    }

    function applyControlFrame(message: WireMessage, parsed: RoomPlayback): void {
        playerLog('control', 'received', { room: parsed });
        state.playback.value = parsed;
        // The skip state rides every playback frame; absent means none now.
        state.sponsor.value = parseSponsorPlayback(message.sponsor);
        applySeekPreview(message);
    }

    function onControl(message: WireMessage, player: RoomPlayerApi | null): void {
        const parsed = toRoomPlayback(message);
        if (!parsed) {
            return;
        }
        if (isStaleControl(clock.controlClock, message)) {
            logStaleControl(message);
            return;
        }
        clock.controlClock = advanceControlClock(clock.controlClock, message);
        applyControlFrame(message, parsed);
        actions.applyToPlayer(player);
    }

    function onPresence(message: WireMessage): void {
        // Per-entry clocks drive the Users strip; the server clock estimate
        // itself comes from session:clock (see onClock in useRoomFeed).
        const batch = message as unknown as PresenceBatchBody;
        state.presenceEntries.value = batch.entries ?? [];
    }

    // session:capabilities carries the viewer capability for local-file
    // playback (minted on join, rotated by viewer:remint answers). Every
    // event refreshes it so rotation takes effect immediately.
    function onCapabilities(message: WireMessage): void {
        const parsed = parseViewerCapability(unwrapPayload(message));
        if (parsed) {
            state.viewerCapability.value = parsed;
        }
    }

    return { onCapabilities, onControl, onPresence };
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
