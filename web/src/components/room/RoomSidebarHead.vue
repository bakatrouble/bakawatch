<script setup lang="ts">
    // Title row of the room sidebar: the Playlist / Logs (/ Watchers) tabs, the Embeds and
    // Room settings icons on the right, and the close X in the bottom sheet.
    // The sheet's drag listeners fall through to the row from the page.
    import { XIcon } from '@lucide/vue';
    import UButton from '@nuxt/ui/components/Button.vue';
    import RoomSidebarActions from './RoomSidebarActions.vue';
    import RoomSidebarTabs from './RoomSidebarTabs.vue';
    import type { SidebarTab } from './sidebar-tab';

    defineProps<{
        panelTab: SidebarTab;
        showWatchers: boolean;
        roomId: string;
        canMutate: boolean;
        canSettings: boolean;
    }>();

    const emit = defineEmits<{
        (e: 'update:tab', value: SidebarTab): void;
        (e: 'settings-click'): void;
        (e: 'close'): void;
    }>();
</script>

<template>
    <div class="room-sidebar-head">
        <room-sidebar-tabs
            :panel-tab="panelTab"
            :show-watchers="showWatchers"
            @update:tab="emit('update:tab', $event)"
        />
        <div class="flex items-center gap-1">
            <room-sidebar-actions
                :room-id="roomId"
                :can-mutate="canMutate"
                :can-settings="canSettings"
                @settings-click="emit('settings-click')"
            />
            <u-button
                type="button"
                class="room-sheet-close"
                color="neutral"
                variant="ghost"
                square
                size="sm"
                aria-label="Close panel"
                title="Close panel"
                @click="emit('close')"
            >
                <x-icon class="size-4" aria-hidden="true" />
            </u-button>
        </div>
    </div>
</template>
