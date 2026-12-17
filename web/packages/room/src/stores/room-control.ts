// Control and session frames for the room store: playback corrections,
// presence batches and the viewer capability used for local-file playback.
// Playback corrections apply to the mounted player through the store's
// actions.

import type { PresenceBatchBody } from '@bakawatch/api/realtime/wire-types.ts';
import type { WireMessage } from '@bakawatch/api/realtime/ws.ts';
import { advanceControlClock, isStaleControl } from '@bakawatch/core/stores/control-clock.ts';
import type { RoomPlayerApi } from '@bakawatch/player/components/RoomPlayer.vue';
import { isRemoteSeekActive } from '@bakawatch/player/playback-sync.ts';
import { playerLog } from '@bakawatch/player/playerLog.ts';
import { parseSponsorPlayback } from '@bakawatch/player/sponsorblock.ts';
import { type RoomPlayback, toRoomPlayback, toSeekPreview } from '@bakawatch/player/sync.ts';
import { unwrapPayload } from '@bakawatch/playlist/composables/usePlaylist.ts';

import { parseViewerCapability } from './room-local-source';
import type { useSeekPreview } from './room-seek-preview';
import type { RoomClock, RoomState } from './room-state';

type SeekPreview = NonNullable<ReturnType<typeof toSeekPreview>>;

// The store actions the control frames drive: the player sync.
interface PlayerSync {
    applyToPlayer: (player: RoomPlayerApi | null) => void;
}

// An explicit `active: false` on a frame without a preview clears the overlay.
function isSeekPreviewCleared(message: WireMessage): boolean {
    const raw =
        message.seekPreview !== null && typeof message.seekPreview === 'object'
            ? (message.seekPreview as Record<string, unknown>)
            : null;
    return raw?.active === false;
}

// Control and session frames: playback corrections, presence batches and the
// viewer capability used for local-file playback.
export function createControlEvents(input: {
    actions: PlayerSync;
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

    // session:capabilities carries the viewer capability for local-file
    // playback (minted on join, rotated by viewer:remint answers). Every
    // event refreshes it so rotation takes effect immediately.
    function onCapabilities(message: WireMessage): void {
        const parsed = parseViewerCapability(unwrapPayload(message));
        if (parsed) {
            state.viewerCapability.value = parsed;
        }
    }

    function onPresence(message: WireMessage): void {
        // Per-entry clocks drive the Users strip; the server clock estimate
        // itself comes from session:clock (see onClock in useRoomFeed).
        const batch = message as unknown as PresenceBatchBody;
        state.presenceEntries.value = batch.entries ?? [];
    }

    return { onCapabilities, onControl, onPresence };
}
