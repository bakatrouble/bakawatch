// Room settings dialog: opens the owner-only RoomSettings panel from // the top bar Settings
button. Rendered only for the owner (the room page // gates it with v-if), like the previous inline
section did.
<script setup lang="ts">
    import UButton from '@nuxt/ui/components/Button.vue';
    import UModal from '@nuxt/ui/components/Modal.vue';
    import type { RoomSecurityController } from '../../composables/useRoomSecurity';
    import RoomSettings from './RoomSettings.vue';

    const props = defineProps<{
        controller: RoomSecurityController;
        open: boolean;
        isOwner?: boolean;
        signedIn?: boolean;
    }>();

    const emit = defineEmits<{ close: [] }>();

    function onOpenChange(open: boolean): void {
        if (!open) {
            emit('close');
        }
    }
</script>

<template>
    <u-modal
        :open="props.open"
        title="Room settings"
        description="Display name, room slug, join password, default join role, and YouTube player for this room."
        :ui="{ content: 'max-h-[80vh] overflow-y-auto sm:max-w-lg' }"
        @update:open="onOpenChange"
    >
        <template #body>
            <room-settings
                :controller="props.controller"
                :is-owner="props.isOwner ?? true"
                :signed-in="props.signedIn ?? false"
            />
        </template>
        <template #footer>
            <u-button type="button" color="neutral" variant="subtle" @click="emit('close')">
                Done
            </u-button>
        </template>
    </u-modal>
</template>
