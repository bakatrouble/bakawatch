<script setup lang="ts">
    // Room actions in the sidebar's tab row, as icon buttons: the Embeds popover and
    // Room settings. The page owns the settings dialog; this emits only.
    import { SettingsIcon } from '@lucide/vue';
    import UButton from '@nuxt/ui/components/Button.vue';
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
        <u-button
            v-if="props.canSettings"
            type="button"
            color="neutral"
            variant="ghost"
            square
            size="sm"
            aria-label="Room settings"
            title="Room settings"
            @click="emit('settings-click')"
        >
            <settings-icon class="size-4" aria-hidden="true" />
        </u-button>
    </div>
</template>
