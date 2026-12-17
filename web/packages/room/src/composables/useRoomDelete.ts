// Room delete dialog flow: DELETE /api/rooms/{id} responses —
// 204 navigates to the landing page; 400/403/404 stay inline in the dialog,
// which stays open.

import { ApiError, type RoomDetail } from '@bakawatch/api/index.ts';
import { useDeleteRoomMutation } from '@bakawatch/api/mutations.ts';
import { guardedAsync } from '@bakawatch/shared/utils/guard.ts';
import { ref } from 'vue';
import type { Router } from 'vue-router';

function describeDeleteError(error: unknown): string {
    if (error instanceof ApiError && error.code === 'confirm-mismatch') {
        return 'Confirmation does not match the room slug.';
    }
    if (error instanceof ApiError && error.code === 'not-allowed') {
        return 'You are not allowed to delete this room.';
    }
    if (error instanceof ApiError && error.code === 'not-found') {
        return 'Room not found. It may already have been deleted.';
    }
    return error instanceof Error ? error.message : 'Delete failed.';
}

export function useRoomDelete(getRoom: () => RoomDetail | null, router: Router) {
    const deleteRoomMutation = useDeleteRoomMutation();
    const confirmDelete = ref(false);
    const deleteBusy = ref(false);
    const deleteError = ref('');

    function openDeleteDialog(): void {
        deleteError.value = '';
        confirmDelete.value = true;
    }

    async function performDelete(roomId: string, typed: string): Promise<void> {
        await guardedAsync(
            async () => {
                await deleteRoomMutation.mutateAsync({ confirm: typed, id: roomId });
                confirmDelete.value = false;
                await router.push('/');
            },
            (error) => {
                deleteError.value = describeDeleteError(error);
            },
        );
    }

    async function onConfirmDelete(typed: string): Promise<void> {
        const room = getRoom();
        if (!room) {
            return;
        }
        deleteBusy.value = true;
        deleteError.value = '';
        try {
            await performDelete(room.id, typed);
        } finally {
            deleteBusy.value = false;
        }
    }

    return { confirmDelete, deleteBusy, deleteError, onConfirmDelete, openDeleteDialog };
}
