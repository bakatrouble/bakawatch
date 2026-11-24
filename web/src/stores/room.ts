// ClientRoomState: the room page's client state as a Pinia
// store. Snapshot/control/presence handlers live here as actions; the
// player-sync math stays in src/player/ and is only called from here.
// Presence parsing helpers live in ./room-presence.
import { defineStore } from 'pinia';
import { computed, ref } from 'vue';
import type { RoomPlayerApi } from '../components/player/RoomPlayer.vue';
import { type ActionLogEntry, parseActionLog } from '../composables/actionLogParse';
import {
    type PlaylistSnapshotItem,
    parseSnapshotItems,
    snapshotDisplayNames,
    unwrapPayload,
} from '../composables/usePlaylist';
import { advanceTargetForEnded } from '../player/advance';
import { waitNoticeText } from '../player/buffering-wait';
import { isRemoteSeekActive } from '../player/playback-sync';
import { playerLog } from '../player/playerLog';
import { getLastRttMs, serverNowEstimateMs } from '../player/server-clock';
import {
    DEFAULT_SPONSOR_SETTINGS,
    parseSponsorPlayback,
    parseSponsorSettings,
    type SponsorBlockSettings,
    type SponsorMark,
    type SponsorPlaybackView,
    visibleSponsorMarks,
} from '../player/sponsorblock';
import { decideSyncAction, type RoomPlayback, toRoomPlayback, toSeekPreview } from '../player/sync';
import type { PresenceBatchBody, PresenceEntry } from '../realtime/wire-types';
import type { WireMessage } from '../realtime/ws';
import {
    logRoomJoin,
    logSnapshotReceived,
    logSyncDecision,
    logSyncSkipped,
} from '../telemetry/events';
import {
    buildPresenceUsers,
    formatMs,
    type ParticipantInfo,
    presenceLine,
    readParticipants,
} from './room-presence';
import { createStallNoticeClock } from './stall-notice';

export type { PresenceUser } from './room-presence';

// Viewer capability for local-file playback: the range route
// needs ?vt=<viewerToken>&uid=<userId>, both from session:capabilities
// (minted on join, rotated by viewer:remint). Stored raw, never guessed.
export interface ViewerCapability {
    token: string;
    uid: string;
}

export function parseViewerCapability(frame: WireMessage): ViewerCapability | null {
    const token = typeof frame.viewerToken === 'string' ? frame.viewerToken : null;
    const uid = typeof frame.userId === 'string' ? frame.userId : null;
    return token && token !== '' && uid && uid !== '' ? { token, uid } : null;
}

// Local-file source: append the viewer capability to the stored
// range-route path. Without a token the player gets '' (never a guess);
// non-local URLs pass through untouched.
export function buildLocalSource(path: string, capability: ViewerCapability | null): string | null {
    if (!path.startsWith('/api/media/local/')) {
        return path;
    }
    if (!capability) {
        return '';
    }
    const sep = path.includes('?') ? '&' : '?';
    return `${path}${sep}vt=${encodeURIComponent(capability.token)}&uid=${encodeURIComponent(capability.uid)}`;
}

// Another viewer's live scrub: shown as "<name> is seeking to
// m:ss" until cleared or 5 s after the last update.
export interface ActiveSeekPreview {
    userId: string;
    name: string;
    targetMs: number;
}

const SEEK_PREVIEW_DISPLAY_MS = 5000;

export const useRoomStore = defineStore('room', () => {
    // Room this state belongs to; ensureRoom() resets everything when the
    // page navigates to another room so no snapshot leaks across rooms.
    const activeRoomId = ref<string | null>(null);
    const snapshotItems = ref<PlaylistSnapshotItem[] | null>(null);
    // Room action log from the latest snapshot (newest first); see useActionLog.
    const actionLogEntries = ref<ActionLogEntry[]>([]);
    const playback = ref<RoomPlayback | null>(null);
    const presenceCount = ref(0);
    const presenceLines = ref<string[]>([]);
    const presenceEntries = ref<PresenceEntry[]>([]);
    // Participant display info (name + role) from the latest snapshot, in
    // both the array and id-keyed-map participant shapes.
    const participantInfo = ref<ParticipantInfo>(new Map());
    // Another viewer's in-progress scrub from room:control
    // (`playback.seekPreview`); shown on the player, cleared on release or
    // 5 s after the last update.
    const seekPreview = ref<ActiveSeekPreview | null>(null);
    // Room the last accepted-join log was emitted for; reset with the room.
    let joinLoggedFor: string | null = null;
    let seekPreviewTimer: number | null = null;
    const seekerNames = ref(new Map<string, string>());
    // The stopped-waiting note after a wait ended at the stall cap.
    const stallNotice = createStallNoticeClock();
    // Synced from the room page: own user id (for isSelf) and the shell
    // playlist rows used until the first snapshot arrives.
    const selfUid = ref<string | null>(null);
    const fallbackItems = ref<PlaylistSnapshotItem[]>([]);

    // Playlist rows for the panel: live snapshot first, the room shell
    // items only until the first snapshot arrives.
    const panelItems = computed<PlaylistSnapshotItem[]>(() => {
        if (snapshotItems.value) {
            return snapshotItems.value;
        }
        return fallbackItems.value;
    });

    // The playlist is a queue: its head is the item playing now.
    const currentItem = computed<PlaylistSnapshotItem | null>(
        () => snapshotItems.value?.[0] ?? null,
    );

    const currentName = computed(
        () => currentItem.value?.name ?? fallbackItems.value[0]?.name ?? 'Nothing queued',
    );

    // Queue advance: the current item's id when end-of-media
    // should advance the queue (a next item exists), else null. The room page
    // passes it to the player as `advance-on-ended`.
    const advanceOnEndedId = computed<string | null>(() => {
        const items = snapshotItems.value;
        if (!items) {
            return null;
        }
        return advanceTargetForEnded(items, currentItem.value?.id ?? '');
    });

    // Viewer capability from the latest session:capabilities (join mint
    // or viewer:remint rotation); cleared on room reset so no token leaks
    // across rooms.
    const viewerCapability = ref<ViewerCapability | null>(null);

    const currentSrc = computed(() => {
        const item = currentItem.value;
        if (!item) {
            return '';
        }
        const playable = item.playableUrl ?? item.sourceUrl;
        if (typeof playable !== 'string' || playable === '') {
            return '';
        }
        const built = buildLocalSource(playable, viewerCapability.value);
        return typeof built === 'string' ? built : '';
    });

    const presenceUsers = computed(() =>
        buildPresenceUsers(presenceEntries.value, participantInfo.value, selfUid.value),
    );

    // Player overlay text for another viewer's live scrub, or null.
    const seekPreviewText = computed<string | null>(() => {
        const preview = seekPreview.value;
        if (!preview) {
            return null;
        }
        return `${preview.name} is seeking to ${formatMs(preview.targetMs)}`;
    });

    // Name for a user id in the wait notice: the viewers strip first, then the
    // snapshot participants, then the raw id.
    function nameOf(userId: string): string {
        const listed = presenceUsers.value.find((user) => user.userId === userId);
        return listed?.name ?? participantInfo.value.get(userId)?.name ?? userId;
    }

    // Player overlay text: the room is waiting for a stalled moderator or owner,
    // or a wait just ended with a viewer dropped at the stall cap.
    const waitText = computed<string | null>(() =>
        waitNoticeText(playback.value, stallNotice.shown.value, nameOf, serverNowEstimateMs()),
    );

    const isHls = computed(() => /\.m3u8(?:[?#]|$)/i.test(currentSrc.value));
    const roomRate = computed(() => playback.value?.playbackRate ?? 1);
    // Effective IFrame flag (room override over the server
    // default) and the raw per-room override from the latest snapshot.
    const youtubeIframe = ref(false);
    const youtubeIframeOverride = ref<boolean | null>(null);
    // Optional room display name from the latest snapshot (null
    // means the slug shows). Never logged; the slug stays the telemetry key.
    const displayName = ref<string | null>(null);
    // SponsorBlock (SYNC-259): the room's settings from the snapshot, and the
    // skip state (pending and last skip) from the room clock.
    const sponsorSettings = ref<SponsorBlockSettings>(DEFAULT_SPONSOR_SETTINGS);
    const sponsor = ref<SponsorPlaybackView | null>(null);

    // Overlay marks of the current item under the room's settings: none when
    // SponsorBlock is off, none in a category set to off.
    const sponsorMarks = computed<SponsorMark[]>(() =>
        visibleSponsorMarks(currentItem.value?.sponsorSegments ?? [], sponsorSettings.value),
    );

    function applyToPlayer(player: RoomPlayerApi | null): void {
        const roomState = playback.value;
        const room = activeRoomId.value ?? undefined;
        if (!player || !roomState) {
            return;
        }
        const local = player.getLocalState();
        if (!local) {
            logSyncSkipped('no-local-state', room);
            return;
        }
        const decision = decideSyncAction(local, roomState, serverNowEstimateMs(), getLastRttMs());
        logSyncDecision(decision, room);
        if (decision.actions.length > 0) {
            playerLog('sync', 'decide', { local, room: roomState, actions: decision.actions });
            player.applyActions(decision.actions);
        }
    }

    function resetRoom(): void {
        activeRoomId.value = null;
        joinLoggedFor = null;
        snapshotItems.value = null;
        actionLogEntries.value = [];
        playback.value = null;
        youtubeIframe.value = false;
        youtubeIframeOverride.value = null;
        displayName.value = null;
        sponsorSettings.value = DEFAULT_SPONSOR_SETTINGS;
        sponsor.value = null;
        presenceCount.value = 0;
        presenceLines.value = [];
        presenceEntries.value = [];
        participantInfo.value = new Map();
        clearSeekPreview();
        stallNotice.clear();
        seekerNames.value = new Map();
        selfUid.value = null;
        fallbackItems.value = [];
        viewerCapability.value = null;
    }

    function clearSeekPreview(): void {
        seekPreview.value = null;
        if (seekPreviewTimer !== null) {
            window.clearTimeout(seekPreviewTimer);
            seekPreviewTimer = null;
        }
    }

    // Show another viewer's scrub for 5 s from this update; each active
    // preview re-arms the timer, an inactive one clears immediately.
    function showSeekPreview(preview: ActiveSeekPreview): void {
        if (seekPreviewTimer !== null) {
            window.clearTimeout(seekPreviewTimer);
        }
        seekPreview.value = preview;
        seekPreviewTimer = window.setTimeout(() => {
            seekPreviewTimer = null;
            seekPreview.value = null;
        }, SEEK_PREVIEW_DISPLAY_MS);
    }
    // Call when the page opens (or navigates to) a room: stale state from
    // the previous room is dropped so mounts never share it.
    function ensureRoom(roomId: string): void {
        if (activeRoomId.value !== roomId) {
            resetRoom();
            activeRoomId.value = roomId;
        }
    }

    function setSelfUid(uid: string | null): void {
        selfUid.value = uid;
    }

    function setFallbackItems(items: PlaylistSnapshotItem[]): void {
        fallbackItems.value = items;
    }

    // room:snapshot carries its fields inside `payload` on the wire
    // Accept top-level fields too for forward compatibility.
    // Returns the snapshot room id so the page can adopt a
    // server-generated slug after a random create. The first snapshot per
    // room logs the accepted join plus counts; every snapshot logs counts.
    function onSnapshot(message: WireMessage): string | null {
        const frame = unwrapPayload(message);
        const items = parseSnapshotItems(frame);
        snapshotItems.value = items;
        actionLogEntries.value = parseActionLog(frame);
        seekerNames.value = snapshotDisplayNames(frame);
        participantInfo.value = readParticipants(frame);
        if (typeof frame.youtubeIframe === 'boolean') {
            youtubeIframe.value = frame.youtubeIframe;
        }
        if (
            frame.youtubeIframeOverride === null ||
            typeof frame.youtubeIframeOverride === 'boolean'
        ) {
            youtubeIframeOverride.value = frame.youtubeIframeOverride;
        }
        // Blank or missing display names fall back to the slug.
        displayName.value =
            typeof frame.displayName === 'string' && frame.displayName.trim() !== ''
                ? frame.displayName
                : null;
        sponsorSettings.value =
            parseSponsorSettings(frame.sponsorBlock) ?? DEFAULT_SPONSOR_SETTINGS;
        sponsor.value = parseSponsorPlayback(frame.sponsor);
        logSnapshotReceived(
            participantInfo.value.size,
            items.length,
            activeRoomId.value ?? undefined,
        );
        if (joinLoggedFor !== activeRoomId.value) {
            joinLoggedFor = activeRoomId.value;
            logRoomJoin('accepted', undefined, activeRoomId.value ?? undefined);
        }
        const id = frame.roomId;
        return typeof id === 'string' && id !== '' ? id : null;
    }

    function onControl(message: WireMessage, player: RoomPlayerApi | null): void {
        const parsed = toRoomPlayback(message);
        if (!parsed) {
            return;
        }
        playerLog('control', 'received', { room: parsed });
        playback.value = parsed;
        // The skip state rides every playback frame; absent means none now.
        sponsor.value = parseSponsorPlayback(message.sponsor);
        stallNotice.note(parsed.stallNotice?.atMs ?? null);
        const preview = toSeekPreview(message);
        if (preview) {
            // Only another viewer's fresh preview shows; our own echo and stale
            // previews never reach the overlay.
            if (isRemoteSeekActive(preview, selfUid.value)) {
                const name =
                    (preview.userId !== null && seekerNames.value.get(preview.userId)) ||
                    preview.userId ||
                    'Someone';
                showSeekPreview({ userId: preview.userId ?? '', name, targetMs: preview.targetMs });
            }
        } else {
            // No active preview in this frame: an explicit `active: false`
            // clears the overlay, other frames leave it to the 5 s timer.
            const raw =
                message.seekPreview !== null && typeof message.seekPreview === 'object'
                    ? (message.seekPreview as Record<string, unknown>)
                    : null;
            if (raw?.active === false) {
                clearSeekPreview();
            }
        }
        applyToPlayer(player);
    }

    function onPresence(message: WireMessage): void {
        // Per-entry clocks drive the Users strip; the server clock estimate
        // itself comes from session:clock (see onClock in useRoomFeed).
        const batch = message as unknown as PresenceBatchBody;
        const entries = batch.entries ?? [];
        presenceCount.value = entries.length;
        presenceEntries.value = entries;
        presenceLines.value = entries.map((entry) => presenceLine(entry, seekerNames.value));
    }

    // session:capabilities carries the viewer capability for local-file
    // playback (minted on join, rotated by viewer:remint answers). Every
    // event refreshes it so rotation takes effect immediately.
    function onCapabilities(message: WireMessage): void {
        const parsed = parseViewerCapability(unwrapPayload(message));
        if (parsed) {
            viewerCapability.value = parsed;
        }
    }

    function onPlayerReady(player: RoomPlayerApi | null): void {
        applyToPlayer(player);
    }

    return {
        activeRoomId,
        snapshotItems,
        actionLogEntries,
        playback,
        waitText,
        presenceCount,
        presenceLines,
        presenceEntries,
        participantInfo,
        seekPreview,
        seekPreviewText,
        seekerNames,
        selfUid,
        fallbackItems,
        viewerCapability,
        panelItems,
        currentItem,
        currentName,
        advanceOnEndedId,
        currentSrc,
        presenceUsers,
        isHls,
        roomRate,
        youtubeIframe,
        youtubeIframeOverride,
        displayName,
        sponsorSettings,
        sponsor,
        sponsorMarks,
        applyToPlayer,
        resetRoom,
        ensureRoom,
        setSelfUid,
        setFallbackItems,
        onSnapshot,
        onCapabilities,
        onControl,
        onPresence,
        onPlayerReady,
    };
});
