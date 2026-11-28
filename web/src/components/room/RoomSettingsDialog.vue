// Room settings dialog: opens the RoomSettings panel from the sidebar's Room settings icon, and //
holds the Danger zone's Delete room (shown only when canDelete). The page gates the dialog with //
v-if on canSettings.
<script setup lang="ts">
    import { Trash2Icon } from '@lucide/vue';
    import UButton from '@nuxt/ui/components/Button.vue';
    import UModal from '@nuxt/ui/components/Modal.vue';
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
    <u-modal
        :open="props.open"
        title="Room settings"
        description="Name, slug, join password, default join role, YouTube player and SponsorBlock for this room."
        :ui="{ content: 'max-h-[80vh] overflow-y-auto sm:max-w-lg' }"
        @update:open="onOpenChange"
    >
        <template #body>
            <room-settings
                :controller="props.controller"
                :is-owner="props.isOwner ?? true"
                :is-site-admin="props.isSiteAdmin ?? false"
                :signed-in="props.signedIn ?? false"
            />
            <section
                v-if="props.canDelete"
                class="mt-4 space-y-2 border-t border-border pt-4"
                aria-labelledby="danger-zone"
            >
                <h3 id="danger-zone" class="text-sm font-semibold text-foreground">Danger zone</h3>
                <p class="text-xs text-muted-foreground">
                    Deleting the room ends it for everyone in it. You confirm with the room slug on
                    the next step.
                </p>
                <u-button type="button" color="error" variant="outline" @click="onDelete">
                    <trash2-icon class="size-3.5" aria-hidden="true" />
                    Delete room
                </u-button>
            </section>
        </template>
        <template #footer>
            <u-button type="button" color="neutral" variant="subtle" @click="emit('close')">
                Done
            </u-button>
        </template>
    </u-modal>
</template>
