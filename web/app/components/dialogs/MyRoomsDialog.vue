<script setup lang="ts">
    import { Eye, Play } from '@lucide/vue';
    import { storeToRefs } from 'pinia';
    import { computed } from 'vue';
    import {
        DialogContent,
        DialogDescription,
        DialogHeader,
        DialogTitle,
        Dialog as UiDialog,
    } from '@/components/ui/dialog';
    import type { MyRoomRow } from '../../api/http/rooms';
    import { useMyRoomsStore } from '../../stores/my-rooms';
    import { currentlyPlaying, partitionRooms } from '../../utils/myRooms';
    import { roomTitle } from '../../utils/roomTitle';
    import LoadingRows from '../common/LoadingRows.vue';

    const props = defineProps<{ open: boolean }>();
    const emit = defineEmits<(event: 'update:open', value: boolean) => void>();

    const store = useMyRoomsStore();
    const { rooms, loading, error } = storeToRefs(store);

    const isOpen = computed({
        get: () => props.open,
        set: (value: boolean) => emit('update:open', value),
    });

    function onOpenChange(next: boolean): void {
        emit('update:open', next);
    }

    function close(): void {
        emit('update:open', false);
    }

    interface RoomSection {
        key: string;
        title: string;
        emptyNote: string;
        rooms: MyRoomRow[];
    }

    const sections = computed<RoomSection[]>(() => {
        const { permanent, temporary } = partitionRooms(rooms.value);
        return [
            {
                key: 'permanent',
                title: 'Permanent Rooms',
                emptyNote: 'No permanent rooms yet.',
                rooms: permanent,
            },
            {
                key: 'temporary',
                title: 'Temporary Rooms',
                emptyNote: 'No temporary rooms yet.',
                rooms: temporary,
            },
        ];
    });

    // Server thumbnail of the current item, if one was generated.
    function thumbnail(room: MyRoomRow): string | null {
        const url = room.currentItem?.thumbnailUrl?.trim() ?? '';
        return url === '' ? null : url;
    }
</script>

<template>
    <ui-dialog :open="isOpen" @update:open="onOpenChange">
        <dialog-content data-testid="my-rooms-dialog">
            <dialog-header>
                <dialog-title>My rooms</dialog-title>
                <dialog-description>Every room your account owns, newest first.</dialog-description>
            </dialog-header>
            <loading-rows
                v-if="loading"
                label="Loading rooms"
                :rows="3"
                row-class="h-14"
                data-testid="my-rooms-loading"
            />
            <p v-else-if="error !== null" class="py-4 text-center text-sm text-destructive">
                {{ error }}
            </p>
            <p
                v-else-if="rooms.length === 0"
                class="py-4 text-center text-sm text-muted-foreground"
            >
                You do not own any rooms yet.
            </p>
            <div v-else class="max-h-80 space-y-4 overflow-y-auto">
                <section v-for="section in sections" :key="section.key" :aria-label="section.title">
                    <h3 class="my-rooms-section-title">
                        {{ section.title }} ({{ section.rooms.length }})
                    </h3>
                    <p v-if="section.rooms.length === 0" class="py-1 text-xs text-muted-foreground">
                        {{ section.emptyNote }}
                    </p>
                    <ul v-else class="space-y-1">
                        <li v-for="room in section.rooms" :key="room.roomId">
                            <router-link
                                :to="{ name: 'room', params: { id: room.roomId } }"
                                class="my-rooms-link"
                                :data-testid="`my-room-link-${room.roomId}`"
                                @click="close"
                            >
                                <span class="my-rooms-thumb">
                                    <img
                                        v-if="thumbnail(room) !== null"
                                        :src="thumbnail(room) ?? ''"
                                        :alt="`Currently playing in ${roomTitle(room.roomId, room.displayName)}`"
                                        class="size-full object-cover"
                                    >
                                    <play
                                        v-else
                                        class="size-5 text-muted-foreground"
                                        aria-hidden="true"
                                    />
                                </span>
                                <span class="min-w-0 flex-1">
                                    <span class="block truncate text-sm font-medium">
                                        {{ roomTitle(room.roomId, room.displayName) }}
                                    </span>
                                    <span v-if="room.displayName" class="my-rooms-room-id">
                                        {{ room.roomId }}
                                    </span>
                                    <span
                                        v-if="currentlyPlaying(room) !== null"
                                        class="block truncate text-xs text-muted-foreground"
                                    >
                                        Currently playing:{{ currentlyPlaying(room) }}
                                    </span>
                                    <span
                                        v-else
                                        class="block truncate text-xs text-muted-foreground"
                                    >
                                        Nothing queued yet.
                                    </span>
                                </span>
                                <span
                                    class="my-rooms-viewers"
                                    :aria-label="`${room.viewerCount} viewers`"
                                    :data-testid="`my-room-viewers-${room.roomId}`"
                                >
                                    <eye class="size-3.5" aria-hidden="true" />
                                    {{ room.viewerCount }}
                                </span>
                            </router-link>
                        </li>
                    </ul>
                </section>
            </div>
        </dialog-content>
    </ui-dialog>
</template>

<style scoped>
    @reference "../../style.css";

    .my-rooms-section-title {
        @apply mb-1 text-xs font-semibold tracking-wide text-muted-foreground uppercase;
    }

    .my-rooms-link {
        @apply flex items-center gap-3 rounded p-2 hover:bg-muted;
    }

    .my-rooms-thumb {
        @apply flex h-12 w-20 shrink-0 items-center justify-center overflow-hidden rounded bg-muted;
    }

    .my-rooms-room-id {
        @apply block truncate font-mono text-xs text-muted-foreground;
    }

    .my-rooms-viewers {
        @apply flex shrink-0 items-center gap-1 text-xs text-muted-foreground;
    }
</style>
