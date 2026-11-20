// Rooms owned by the logged-in account (GET /api/me/rooms), backed by the
// shared ['me', 'rooms'] query entry. Same public API as before: App.vue
// calls load() when the dialog opens; the dialog reads rooms/loading/error.
import { useQuery, useQueryCache } from '@pinia/colada';
import { defineStore } from 'pinia';
import { computed, ref } from 'vue';
import type { MyRoomRow } from '../api';
import { listMyRooms } from '../api/http';
import { queryKeys } from '../api/queries';

export const useMyRoomsStore = defineStore('myRooms', () => {
    // Lazy: no fetch until load() refetches, so mounting the dialog (or the
    // store in App.vue) never hits the API for anonymous visitors.
    const myRoomsQuery = useQuery({
        key: [...queryKeys.myRooms],
        query: () => listMyRooms(),
        enabled: false,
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

    function reset(): void {
        useQueryCache().setQueryData([...queryKeys.myRooms], []);
    }

    return { rooms, loading, error, load, reset, open, show };
});
