// Room settings dialog: opens the RoomSettings panel from the sidebar's Room settings icon, and //
holds the Danger zone's Delete room (shown only when canDelete). The page gates the dialog with //
v-if on canSettings.
<script setup lang="ts">
    import { Trash2 } from '@lucide/vue';
    import { Button as UiButton } from '@/components/ui/button';
    import {
        DialogContent,
        DialogDescription,
        DialogFooter,
        DialogHeader,
        DialogTitle,
        Dialog as UiDialog,
    } from '@/components/ui/dialog';
    import type { RoomSecurityController } from '../../composables/useRoomSecurity';
    import RoomSettings from './RoomSettings.vue';

    const props = defineProps<{
        controller: RoomSecurityController;
        open: boolean;
        isOwner?: boolean;
        isSiteAdmin?: boolean;
        signedIn?: boolean;
        canDelete?: boolean;
    }>();

    const emit = defineEmits<{ close: []; 'delete-click': [] }>();

    function onOpenChange(open: boolean): void {
        if (!open) {
            emit('close');
        }
    }

    // The delete confirmation is a dialog of its own: leave settings for it.
    function onDelete(): void {
        emit('close');
        emit('delete-click');
    }
</script>

<template>
    <ui-dialog :open="props.open" @update:open="onOpenChange">
        <dialog-content
            class="flex h-[min(34rem,80vh)] flex-col overflow-hidden sm:w-lg sm:max-w-lg"
            data-testid="room-settings-dialog"
        >
            <dialog-header>
                <dialog-title>Room settings</dialog-title>
            </dialog-header>
            <div class="flex min-h-0 flex-1 flex-col gap-4">
                <room-settings
                    :controller="props.controller"
                    :is-owner="props.isOwner ?? true"
                    :is-site-admin="props.isSiteAdmin ?? false"
                    :signed-in="props.signedIn ?? false"
                    :can-delete="props.canDelete"
                    @delete-click="onDelete"
                />
            </div>
            <dialog-footer class="shrink-0">
                <ui-button
                    type="button"
                    variant="secondary"
                    data-testid="room-settings-done"
                    @click="emit('close')"
                >
                    Done
                </ui-button>
            </dialog-footer>
        </dialog-content>
    </ui-dialog>
</template>
