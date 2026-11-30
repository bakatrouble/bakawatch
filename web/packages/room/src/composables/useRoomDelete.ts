// Room delete dialog flow: DELETE /api/rooms/{id} responses —
// 204 navigates to the landing page; 400/403/404 stay inline in the dialog,
// which stays open.

import { ApiError, type RoomDetail } from '@bakawatch/api/index.ts';
import { useDeleteRoomMutation } from '@bakawatch/api/mutations.ts';
import { ref } from 'vue';
import type { Router } from 'vue-router';

export function useRoomDelete(getRoom: () => RoomDetail | null, router: Router) {
    const deleteRoomMutation = useDeleteRoomMutation();
    const confirmDelete = ref(false);
    const deleteBusy = ref(false);
    const deleteError = ref('');

    function openDeleteDialog(): void {
        deleteError.value = '';
        confirmDelete.value = true;
    }

    async function onConfirmDelete(typed: string): Promise<void> {
        const room = getRoom();
        if (!room) {
            return;
        }
        deleteBusy.value = true;
        deleteError.value = '';
        try {
            await deleteRoomMutation.mutateAsync({ id: room.id, confirm: typed });
            confirmDelete.value = false;
            await router.push('/');
        } catch (err) {
            if (err instanceof ApiError && err.code === 'confirm-mismatch') {
                deleteError.value = 'Confirmation does not match the room slug.';
            } else if (err instanceof ApiError && err.code === 'not-allowed') {
                deleteError.value = 'You are not allowed to delete this room.';
            } else if (err instanceof ApiError && err.code === 'not-found') {
                deleteError.value = 'Room not found. It may already have been deleted.';
            } else {
                deleteError.value = err instanceof Error ? err.message : 'Delete failed.';
            }
        } finally {
            deleteBusy.value = false;
        }
    }

    return { confirmDelete, deleteBusy, deleteError, openDeleteDialog, onConfirmDelete };
}
