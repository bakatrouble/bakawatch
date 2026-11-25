<script setup lang="ts">
    // The room sidebar's content under its tabs: the playlist or the action log, and
    // the viewer list. In the bottom sheet the viewers show only on their own
    // Watchers tab; the side panel always shows them below the other content.
    import type { useLocalShare } from '../../composables/useLocalShare';
    import type { useParticipantModeration } from '../../composables/useParticipantModeration';
    import type { PlaylistSnapshotItem, usePlaylist } from '../../composables/usePlaylist';
    import type { PresenceUser } from '../../composables/useRoomFeed';
    import type { RoomRole } from '../../realtime/wire-types';
    import RoomActionLog from '../logs/RoomActionLog.vue';
    import PlaylistPanel from '../playlist/PlaylistPanel.vue';
    import RoomPresence from './RoomPresence.vue';
    import type { SidebarTab } from './sidebar-tab';

    defineProps<{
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
</script>

<template>
    <div v-if="panelTab !== 'watchers'" class="flex min-h-0 flex-1 flex-col">
        <playlist-panel
            v-if="panelTab === 'playlist'"
            class="min-h-0 flex-1"
            :items="items"
            :can-mutate="canMutate"
            :controller="playlist"
            :share="share"
        />
        <room-action-log v-else class="min-h-0 flex-1" :default-open="true" />
    </div>
    <room-presence
        v-if="!sheetMode || panelTab === 'watchers'"
        :users="users"
        :viewer-role="viewerRole"
        @set-role="moderation.setRole"
        @kick="moderation.kick"
    />
</template>
