<script setup lang="ts">
    // The room sidebar's content under its tabs: the playlist or the action log, and
    // the viewer list. In the bottom sheet the viewers show only on their own
    // Watchers tab; the side panel always shows them below the other content.
    import { ref, watch } from 'vue';
    import type { useLocalShare } from '../../composables/useLocalShare';
    import type { useParticipantModeration } from '../../composables/useParticipantModeration';
    import type { PlaylistSnapshotItem, usePlaylist } from '../../composables/usePlaylist';
    import type { PresenceUser } from '../../composables/useRoomFeed';
    import type { RoomRole } from '../../realtime/wire-types';
    import RoomActionLog from '../logs/RoomActionLog.vue';
    import PlaylistPanel from '../playlist/PlaylistPanel.vue';
    import RoomPresence from './RoomPresence.vue';
    import type { SidebarTab } from './sidebar-tab';

    const props = defineProps<{
        panelTab: SidebarTab;
        sheetMode: boolean;
        canMutate: boolean;
        items: PlaylistSnapshotItem[];
        playlist: ReturnType<typeof usePlaylist>;
        share: ReturnType<typeof useLocalShare>;
        users: PresenceUser[];
        viewerRole: RoomRole | null;
        moderation: ReturnType<typeof useParticipantModeration>;
    }>();

    // Tab order decides the slide direction: a later tab slides in from the right.
    const TAB_ORDER: SidebarTab[] = ['playlist', 'logs', 'watchers'];
    const slideDirection = ref<'left' | 'right'>('right');
    watch(
        () => props.panelTab,
        (next, prev) => {
            slideDirection.value =
                TAB_ORDER.indexOf(next) >= TAB_ORDER.indexOf(prev) ? 'right' : 'left';
        },
    );
</script>

<template>
    <!-- The clip box stays put while the slide moves the panel inside it, so the
         offset never reaches the sidebar and no scrollbar appears around it. -->
    <div
        class="room-sidebar-body-panel flex min-h-0 flex-col"
        :class="panelTab === 'watchers' ? '' : 'flex-1'"
    >
        <transition :name="`slide-${slideDirection}`" mode="out-in">
            <div
                v-if="panelTab !== 'watchers'"
                :key="panelTab"
                class="flex min-h-0 flex-1 flex-col"
            >
                <playlist-panel
                    v-if="panelTab === 'playlist'"
                    class="min-h-0 flex-1"
                    :items="items"
                    :can-mutate="canMutate"
                    :controller="playlist"
                    :share="share"
                />
                <room-action-log v-else class="min-h-0 flex-1" embedded />
            </div>
        </transition>
    </div>
    <room-presence
        v-if="!sheetMode || panelTab === 'watchers'"
        :users="users"
        :viewer-role="viewerRole"
        @set-role="moderation.setRole"
        @kick="moderation.kick"
    />
</template>

<style scoped>
    /* Tab content slides out one way and the next tab slides in from the same side. */
    .room-sidebar-body-panel {
        /* Clip sideways overflow at all times, so the slide's offset never shows a
           horizontal scrollbar when the animation ends. */
        overflow-x: clip;
    }

    .slide-right-enter-active,
    .slide-right-leave-active,
    .slide-left-enter-active,
    .slide-left-leave-active {
        transition:
            transform 220ms cubic-bezier(0.22, 1, 0.36, 1),
            opacity 220ms ease;
        overflow: hidden;
    }

    .slide-right-enter-from,
    .slide-left-leave-to {
        transform: translateX(1.5rem);
        opacity: 0;
    }

    .slide-right-leave-to,
    .slide-left-enter-from {
        transform: translateX(-1.5rem);
        opacity: 0;
    }

    @media (prefers-reduced-motion: reduce) {
        .slide-right-enter-active,
        .slide-right-leave-active,
        .slide-left-enter-active,
        .slide-left-leave-active {
            transition: none;
        }
    }
</style>
