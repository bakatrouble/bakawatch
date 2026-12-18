// Admin all-rooms list with slug-confirmed delete. Both the // table (GET /api/admin/rooms, paged
until total) and the delete action // (DELETE /api/rooms/ { id}) hit the real backend.
<script setup lang="ts">
import type { AdminRoomRow } from '@bakawatch/api/generated/types.gen.ts';
import { ApiError } from '@bakawatch/api/index.ts';
import { useDeleteRoomMutation } from '@bakawatch/api/mutations.ts';
import { useAdminRoomsQuery } from '@bakawatch/api/queries.ts';
import DeleteRoomDialog from '@bakawatch/room/components/DeleteRoomDialog.vue';
import { guardedAsync } from '@bakawatch/shared/utils/guard.ts';
import { UiButton } from '@bakawatch/ui/components/button/index.ts';
import { computed, ref } from 'vue';

const roomsQuery = useAdminRoomsQuery();
const deleteRoomMutation = useDeleteRoomMutation();

const rooms = computed<AdminRoomRow[]>(() => roomsQuery.data.value ?? []);
// Query (load) errors stay inline like before; dialog errors stay in the
// dialog. A failed delete keeps the table error untouched.
const error = computed(() => {
    const queryError = roomsQuery.error.value;
    if (queryError === null) {
        return '';
    }
    return queryError instanceof Error ? queryError.message : 'Could not load rooms.';
});
const pending = ref<AdminRoomRow | null>(null);
const busy = ref(false);
const deleteError = ref('');

// DELETE /api/rooms/{id} responses: 204 clears the dialog
// and the invalidated table refetches; 400/401/403/404 stay inline in
// the dialog, which stays open.
function deleteFailureMessage(failure: unknown): string {
    if (failure instanceof ApiError && failure.code === 'confirm-mismatch') {
        return 'Confirmation does not match the room slug.';
    }
    if (failure instanceof ApiError && failure.code === 'not-logged-in') {
        return 'Log in as a site admin to delete rooms.';
    }
    if (failure instanceof ApiError && failure.code === 'not-allowed') {
        return 'You are not allowed to delete rooms.';
    }
    if (failure instanceof ApiError && failure.code === 'not-found') {
        return 'Room not found. It may already have been deleted.';
    }
    return failure instanceof Error ? failure.message : 'Delete failed.';
}

async function onConfirmDelete(typed: string): Promise<void> {
    if (!pending.value) {
        return;
    }
    const target = pending.value;
    busy.value = true;
    deleteError.value = '';
    await guardedAsync(
        async () => {
            await deleteRoomMutation.mutateAsync({ confirm: typed, id: target.id });
            pending.value = null;
        },
        (error_) => {
            deleteError.value = deleteFailureMessage(error_);
        },
    );
    busy.value = false;
}

function onCloseDialog(): void {
    pending.value = null;
    deleteError.value = '';
}
</script>

<template>
    <section class="panel-card">
        <h2 class="text-lg font-semibold">All rooms</h2>
        <p v-if="error !== ''" class="form-error">{{ error }}</p>
        <ul class="mt-3 space-y-2 text-sm">
            <li
                v-for="room in rooms"
                :key="room.id"
                class="admin-rooms-row"
                :data-testid="`admin-room-${room.slug}`"
            >
                <span class="flex-1">
                    {{ room.slug }}
                    ({{ room.participantCount }}
                    participants)
                </span>
                <ui-button
                    variant="destructive"
                    size="xs"
                    type="button"
                    :data-testid="`admin-room-delete-${room.slug}`"
                    @click="pending = room"
                >
                    Delete
                </ui-button>
            </li>
        </ul>
        <p v-if="rooms.length === 0" class="mt-3 text-sm text-muted-foreground">No rooms.</p>
        <delete-room-dialog
            v-if="pending"
            :slug="pending.slug"
            :busy="busy"
            :server-error="deleteError"
            @close="onCloseDialog"
            @confirm="onConfirmDelete"
        />
    </section>
</template>

<style scoped>
@reference "@bakawatch/ui/style.css";

.admin-rooms-row {
    @apply flex items-center gap-2 rounded-xl border border-border bg-black/40 px-3 py-2;
}
</style>
