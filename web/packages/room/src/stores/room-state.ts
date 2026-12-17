// Room store state: the reactive refs of one room and its mutable clock.
// The frame handlers (room-snapshot, room-control) take this state as an
// argument; none of them imports the store factory.

import type { PresenceEntry } from '@bakawatch/api/realtime/wire-types.ts';
import { emptyControlClock, type ControlClock } from '@bakawatch/core/stores/control-clock.ts';
import {
    DEFAULT_SPONSOR_SETTINGS,
    type SponsorBlockSettings,
    type SponsorPlaybackView,
} from '@bakawatch/player/sponsorblock.ts';
import type { RoomPlayback } from '@bakawatch/player/sync.ts';
import type { PlaylistSnapshotItem } from '@bakawatch/playlist/composables/usePlaylist.ts';
import { ref } from 'vue';

import type { ActionLogEntry } from '../composables/actionLogParse';
import type { ViewerCapability } from './room-local-source';
import type { ParticipantInfo } from './room-presence';

// Mutable, non-reactive values the room handlers keep: the control clock and
// the room the accepted-join log was last emitted for.
export interface RoomClock {
    controlClock: ControlClock;
    joinLoggedFor: string | null;
}

// The reactive state, created away from the handlers so each stays a short
// list.
export function createRoomState() {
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

export type RoomState = Omit<ReturnType<typeof createRoomState>, 'clock'>;
