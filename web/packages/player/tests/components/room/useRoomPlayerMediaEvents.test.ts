import { describe, expect, it, vi } from 'vitest';
import { ref } from 'vue';

import { useRoomPlayerMediaEvents } from '../../../src/components/room/useRoomPlayerMediaEvents';
import type { RoomPlayerSync } from '../../../src/components/room/useRoomPlayerSync';

vi.mock('@bakawatch/shared/telemetry/ui-error.ts', () => ({ reportUiError: vi.fn() }));

// The media element and sync surface the error path reads.
function setup(mediaError: { code: number; message: string } | null) {
    const sync = {
        describeError: () => mediaError?.message || 'playback error',
        logTransition: vi.fn(),
        mediaElement: () => ({ error: mediaError }),
        readTimeSec: () => 0,
        setBuffering: vi.fn(),
        setMediaError: vi.fn(),
    } as unknown as RoomPlayerSync;
    const emit = vi.fn();
    const events = useRoomPlayerMediaEvents({
        advanceOnEnded: () => null,
        autoplayBlocked: ref(false),
        emit: emit as never,
        itemId: () => 'item-1',
        player: () => null,
        sync,
        volume: { apply: vi.fn() },
    });
    return { emit, events, sync };
}

describe('media error reports', () => {
    it('reports a failure the browser names to the room', () => {
        const { emit, events } = setup({ code: 4, message: 'source not supported' });
        events.onMediaError();
        expect(emit).toHaveBeenCalledWith('item-error', 'item-1', 'source not supported');
    });

    it('keeps an unexplained error on this viewer only', () => {
        const { emit, events, sync } = setup(null);
        events.onMediaError();
        expect(emit).not.toHaveBeenCalledWith('item-error', expect.anything(), expect.anything());
        expect(emit).toHaveBeenCalledWith('presence-change');
        expect(sync.setMediaError).toHaveBeenCalledWith('playback error');
    });
});
