// Rooms owned by the logged-in account (GET /api/me/rooms), backed by the
// shared ['me', 'rooms'] query entry. Same public API as before: App.vue
// calls load() when the dialog opens; the dialog reads rooms/loading/error.

import { listMyRooms } from '@bakawatch/api/http/index.ts';
import type { MyRoomRow } from '@bakawatch/api/index.ts';
import { queryKeys } from '@bakawatch/api/queries.ts';
import { useQuery } from '@pinia/colada';
import { defineStore } from 'pinia';
import { computed, ref } from 'vue';

export const useMyRoomsStore = defineStore('myRooms', () => {
    // Lazy: no fetch until load() refetches, so mounting the dialog (or the
    // store in App.vue) never hits the API for anonymous visitors.
    const myRoomsQuery = useQuery({
        enabled: false,
        key: [...queryKeys.myRooms],
        query: () => listMyRooms(),
    });

    const rooms = computed<MyRoomRow[]>(() => myRoomsQuery.data.value ?? []);
    const loading = computed<boolean>(() => myRoomsQuery.isLoading.value);
    const error = computed<string | null>(() => {
        const err = myRoomsQuery.error.value;
        if (err === null) {
            return null;
        }
        return err instanceof Error ? err.message : 'Could not load rooms.';
    });

    async function load(): Promise<void> {
        if (loading.value) {
            return;
        }
        await myRoomsQuery.refetch();
    }

    // Dialog visibility lives here so any header can open it.
    const open = ref(false);

    function show(): void {
        open.value = true;
        void load();
    }

    return { error, load, loading, open, rooms, show };
});
