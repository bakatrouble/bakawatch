<script setup lang="ts">
    // Room actions at the top of the sidebar: Embeds popover, Settings and
    // Delete room. The page owns the dialogs; this emits only.
    import { SettingsIcon, Trash2Icon } from '@lucide/vue';
    import UButton from '@nuxt/ui/components/Button.vue';
    import EmbedsPopover from './EmbedsPopover.vue';

    const props = defineProps<{
        roomId: string;
        canMutate: boolean;
        canSettings: boolean;
        canDelete: boolean;
    }>();

    const emit = defineEmits<{
        (e: 'settings-click'): void;
        (e: 'delete-click'): void;
    }>();
</script>

<template>
    <div class="flex flex-wrap items-center gap-1.5">
        <embeds-popover :room-id="props.roomId" :can-mutate="props.canMutate" />
        <u-button
            v-if="props.canSettings"
            type="button"
            color="neutral"
            variant="outline"
            size="sm"
            @click="emit('settings-click')"
        >
            <settings-icon class="size-3.5" aria-hidden="true" />
            Settings
        </u-button>
        <u-button
            v-if="props.canDelete"
            type="button"
            color="error"
            size="sm"
            @click="emit('delete-click')"
        >
            <trash2-icon class="size-3.5" aria-hidden="true" />
            Delete room
        </u-button>
    </div>
</template>
