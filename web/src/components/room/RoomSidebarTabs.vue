<script setup lang="ts">
    import { ListVideoIcon, ScrollTextIcon } from '@lucide/vue';

    // Playlist / Logs switch at the top of the room sidebar. Viewers live at its bottom.
    defineProps<{ panelTab: 'playlist' | 'logs' }>();
    const emit = defineEmits<(e: 'update:tab', value: 'playlist' | 'logs') => void>();
</script>

<template>
    <fieldset class="room-sidebar-tabs">
        <legend class="sr-only">Sidebar view</legend>
        <u-button
            type="button"
            color="neutral"
            :variant="panelTab === 'playlist' ? 'subtle' : 'ghost'"
            size="sm"
            :aria-pressed="panelTab === 'playlist'"
            @click="emit('update:tab', 'playlist')"
        >
            <list-video-icon class="size-3.5" aria-hidden="true" />
            Playlist
        </u-button>
        <u-button
            type="button"
            color="neutral"
            :variant="panelTab === 'logs' ? 'subtle' : 'ghost'"
            size="sm"
            :aria-pressed="panelTab === 'logs'"
            @click="emit('update:tab', 'logs')"
        >
            <scroll-text-icon class="size-3.5" aria-hidden="true" />
            Logs
        </u-button>
    </fieldset>
</template>

<style scoped>
    @reference "../../style.css";

    .room-sidebar-tabs {
        @apply m-0 flex items-center gap-0.5 self-start rounded-lg border border-border p-0.5;
    }
</style>
