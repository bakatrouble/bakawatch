<script setup lang="ts">
    import { ListVideo, ScrollText, Users } from '@lucide/vue';
    import { Tabs, TabsList, TabsTrigger } from '@/components/ui/tabs';
    import type { SidebarTab } from './sidebar-tab';

    // Playlist / Logs switch at the top of the room sidebar. In the bottom sheet a
    // Watchers tab joins them; the side panel shows the viewers at its bottom.
    // Same segmented tab bar as the other tabs: the active tab is the sliding indicator.
    defineProps<{ panelTab: SidebarTab; showWatchers: boolean }>();
    const emit = defineEmits<(e: 'update:tab', value: SidebarTab) => void>();

    function onUpdate(value: string | number): void {
        if (value === 'playlist' || value === 'logs' || value === 'watchers') {
            emit('update:tab', value);
        }
    }
</script>

<template>
    <tabs :model-value="panelTab" class="room-sidebar-tabs-root" @update:model-value="onUpdate">
        <tabs-list class="room-sidebar-tabs" aria-label="Sidebar view">
            <tabs-trigger
                value="playlist"
                size="sm"
                data-testid="room-sidebar-tab-playlist"
                :aria-pressed="panelTab === 'playlist'"
            >
                <list-video class="size-3.5" aria-hidden="true" />
                Playlist
            </tabs-trigger>
            <tabs-trigger
                value="logs"
                size="sm"
                data-testid="room-sidebar-tab-logs"
                :aria-pressed="panelTab === 'logs'"
            >
                <scroll-text class="size-3.5" aria-hidden="true" />
                Logs
            </tabs-trigger>
            <tabs-trigger
                v-if="showWatchers"
                value="watchers"
                size="sm"
                data-testid="room-sidebar-tab-watchers"
                :aria-pressed="panelTab === 'watchers'"
            >
                <users class="size-3.5" aria-hidden="true" />
                Watchers
            </tabs-trigger>
        </tabs-list>
    </tabs>
</template>

<style scoped>
    @reference "../../style.css";

    .room-sidebar-tabs-root {
        @apply w-auto self-start;
    }

    .room-sidebar-tabs {
        @apply m-0 w-auto self-start h-auto;
    }
</style>
