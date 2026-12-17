import type { PlaylistSnapshotItem } from '@bakawatch/playlist/composables/usePlaylist.ts';
import { createPinia, setActivePinia } from 'pinia';
import { beforeEach, describe, expect, it } from 'vitest';

import { useRoomStore } from '../../src/stores/room';

function queuedItem(): PlaylistSnapshotItem {
    return { id: 'item-1', name: 'Clip' } as unknown as PlaylistSnapshotItem;
}

describe('room store across a slug rename', () => {
    beforeEach(() => {
        setActivePinia(createPinia());
    });

    it('keeps the room state when the id follows a rename', () => {
        const store = useRoomStore();
        store.ensureRoom('old-slug');
        store.setFallbackItems([queuedItem()]);

        store.renameRoom('new-slug');
        store.ensureRoom('new-slug');

        expect(store.activeRoomId).toBe('new-slug');
        expect(store.fallbackItems).toHaveLength(1);
    });

    it('a different room id still resets the state', () => {
        const store = useRoomStore();
        store.ensureRoom('old-slug');
        store.setFallbackItems([queuedItem()]);

        store.ensureRoom('other-room');

        expect(store.activeRoomId).toBe('other-room');
        expect(store.fallbackItems).toHaveLength(0);
    });
});
