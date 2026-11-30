<script setup lang="ts">
    // Room actions in the sidebar's tab row, as icon buttons: the Embeds popover and
    // Room settings. The page owns the settings dialog; this emits only.
    import { Settings } from '@lucide/vue';
    import { Button as UiButton } from '@/components/ui/button';
    import EmbedsPopover from './EmbedsPopover.vue';

    const props = defineProps<{
        roomId: string;
        canMutate: boolean;
        canSettings: boolean;
    }>();

    const emit = defineEmits<(e: 'settings-click') => void>();
</script>

<template>
    <div class="flex items-center gap-1">
        <embeds-popover :room-id="props.roomId" :can-mutate="props.canMutate" />
        <ui-button
            v-if="props.canSettings"
            type="button"
            variant="ghost"
            size="icon-sm"
            aria-label="Room settings"
            title="Room settings"
            data-testid="room-sidebar-settings-button"
            @click="emit('settings-click')"
        >
            <settings class="size-4" aria-hidden="true" />
        </ui-button>
    </div>
</template>
