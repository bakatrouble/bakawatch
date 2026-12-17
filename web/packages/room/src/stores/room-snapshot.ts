// Snapshot handling for the room store: one room:snapshot frame may be a
// join reply (which can replace the clock) or a late frame from another
// node (which is dropped). Returns the snapshot's room id to the page.

import type { WireMessage } from '@bakawatch/api/realtime/ws.ts';
import {
    acceptJoinReply,
    advanceControlClock,
    type ControlClock,
    isStaleControl,
} from '@bakawatch/core/stores/control-clock.ts';
import { playerLog } from '@bakawatch/player/playerLog.ts';
import {
    DEFAULT_SPONSOR_SETTINGS,
    parseSponsorPlayback,
    parseSponsorSettings,
} from '@bakawatch/player/sponsorblock.ts';
import {
    type PlaylistSnapshotItem,
    parseSnapshotItems,
    snapshotDisplayNames,
    unwrapPayload,
} from '@bakawatch/playlist/composables/usePlaylist.ts';
import { logRoomJoin, logSnapshotReceived } from '@bakawatch/shared/telemetry/events.ts';

import { parseActionLog } from '../composables/actionLogParse';
import { readParticipants } from './room-presence';
import type { RoomClock, RoomState } from './room-state';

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

// Snapshot handling: one frame may be a join reply (which can replace the
// clock) or a late frame from another node (which is dropped).
export function createSnapshotEvents(input: { clock: RoomClock; state: RoomState }) {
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
