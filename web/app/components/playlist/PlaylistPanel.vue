<script setup lang="ts">
    // Playlist panel: the room queue from room:snapshot. The head (index 0) is the
    // current item and sits in its own card; the rest form the queue. Owners and
    // co-hosts add, reorder (drag), skip and remove; guests see the queue read-only.
    // All sends go through the usePlaylist controller prop, and snapshot fan-out
    // refreshes the list, so the panel emits no change events. Local-file shares go
    // through the useLocalShare controller prop.
    import { ListVideo, Plus, Upload } from '@lucide/vue';
    import { type ComponentPublicInstance, computed, ref } from 'vue';
    import { Badge } from '@/components/ui/badge';
    import { Button as UiButton } from '@/components/ui/button';
    import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card';
    import { InputGroup, InputGroupButton } from '@/components/ui/input';
    import { usePlaylistDrag } from '../../composables/playlistDrag';
    import { isPlaylistLink } from '../../composables/playlistImport';
    import type { LocalShareController } from '../../composables/useLocalShare';
    import type { PlaylistController, PlaylistSnapshotItem } from '../../composables/usePlaylist';
    import './PlaylistPanel.css';
    import PlaylistImportDialog from './PlaylistImportDialog.vue';
    import PlaylistRow from './PlaylistRow.vue';

    const props = defineProps<{
        items: PlaylistSnapshotItem[];
        canMutate: boolean;
        controller: PlaylistController;
        share?: LocalShareController | null;
    }>();

    const { rows, dragId, canDrag, bindRow, onPointerDown } = usePlaylistDrag<PlaylistSnapshotItem>(
        {
            canMutate: () => props.canMutate,
            items: () => props.items,
            moveItem: (itemId, to) => props.controller.moveItem(itemId, to),
        },
    );

    const addUrl = ref('');

    const head = computed<PlaylistSnapshotItem | null>(() => props.items[0] ?? null);
    // The head is the current item, shown in its own card; the list holds the rest.
    const queuedRows = computed(() => rows.value.filter((row) => row.index > 0));
    const queuedCount = computed(() => Math.max(props.items.length - 1, 0));
    const addError = computed(() => props.controller.addError.value);
    const shareBusy = computed(() => props.share?.sharing.value ?? false);
    const shareError = computed(() => props.share?.shareError.value ?? '');
    const restoreList = computed(() => props.share?.restoreCandidates.value ?? []);
    const restoreMessage = computed(() => props.share?.restoreNotice.value ?? '');
    const regrantBusy = computed(() => props.share?.regranting.value ?? false);

    async function onAdd(): Promise<void> {
        // Playlist links open the import dialog; single links keep the direct add path.
        if (isPlaylistLink(addUrl.value)) {
            props.controller.requestPreview(addUrl.value);
            return;
        }
        if (await props.controller.addUrl(addUrl.value)) {
            addUrl.value = '';
        }
    }

    function onShare(): void {
        void props.share?.pickAndShare();
    }

    function onRegrant(): void {
        void props.share?.regrantAccess();
    }
</script>

<template>
    <section class="flex min-h-0 flex-col gap-3" aria-label="playlist" data-testid="playlist-panel">
        <playlist-import-dialog :controller="props.controller" />
        <p v-if="shareError !== ''" class="text-xs text-destructive" role="alert">
            {{ shareError }}
        </p>
        <div v-if="props.canMutate && props.share" class="flex flex-col gap-1">
            <div v-if="restoreList.length > 0" class="flex flex-col gap-1">
                <p class="text-xs text-amber-300" role="status">{{ restoreMessage }}</p>
                <ul class="text-xs text-muted-foreground">
                    <li v-for="candidate in restoreList" :key="candidate.localMediaId">
                        {{ candidate.filename }}
                    </li>
                </ul>
                <ui-button
                    type="button"
                    variant="outline"
                    size="xs"
                    :disabled="regrantBusy"
                    @click="onRegrant"
                >
                    {{ regrantBusy ? 'Re-granting…' : 'Re-grant file access' }}
                </ui-button>
            </div>
            <p v-else-if="restoreMessage !== ''" class="text-xs text-amber-300" role="status">
                {{ restoreMessage }}
            </p>
        </div>

        <card v-if="props.canMutate" class="gap-0 py-3">
            <card-content class="px-3 pb-0">
                <form class="flex flex-col gap-2" @submit.prevent="onAdd">
                    <input-group class="bg-transparent">
                        <input
                            v-model="addUrl"
                            type="url"
                            placeholder="Media URL"
                            aria-label="media url"
                            class="min-w-0 flex-1"
                            data-testid="playlist-media-url-input"
                        >
                        <input-group-button
                            type="submit"
                            variant="default"
                            aria-label="Add Media"
                            title="Add Media"
                            :disabled="addUrl.trim() === ''"
                            data-testid="playlist-add-media"
                        >
                            <plus class="size-4" aria-hidden="true" />
                        </input-group-button>
                        <input-group-button
                            v-if="props.share"
                            type="button"
                            variant="outline"
                            aria-label="Share Local File"
                            title="Share Local File"
                            :disabled="shareBusy"
                            data-testid="playlist-share-local-file"
                            @click="onShare"
                        >
                            <upload class="size-4" aria-hidden="true" />
                        </input-group-button>
                    </input-group>
                    <p
                        v-if="addError !== ''"
                        class="text-xs text-destructive"
                        role="alert"
                        data-testid="playlist-add-error"
                    >
                        {{ addError }}
                    </p>
                </form>
            </card-content>
        </card>

        <card v-if="head !== null" class="gap-0 py-0">
            <card-content class="p-0">
                <ul class="divide-y divide-border/60">
                    <playlist-row
                        :item="head"
                        :position="0"
                        :playing="true"
                        :can-mutate="props.canMutate"
                        :count="props.items.length"
                        :controller="props.controller"
                    />
                </ul>
            </card-content>
        </card>

        <card class="flex min-h-0 flex-1 flex-col gap-0 overflow-hidden py-0">
            <card-header class="gap-1 px-4 py-3">
                <div class="flex flex-wrap items-center justify-between gap-2">
                    <div class="flex items-center gap-2">
                        <card-title class="flex items-center gap-2 text-sm font-semibold">
                            <list-video class="size-4 text-primary" aria-hidden="true" />
                            Playlist
                        </card-title>
                        <badge variant="default" class="font-mono text-xs">
                            {{ queuedCount }}
                        </badge>
                    </div>
                </div>
            </card-header>

            <card-content class="min-h-0 flex-1 overflow-y-auto p-0">
                <ul v-if="queuedCount > 0" class="playlist-list divide-y divide-border/60">
                    <playlist-row
                        v-for="{ item, index } in queuedRows"
                        :key="item.id"
                        :item="item"
                        :position="index"
                        :playing="false"
                        :can-mutate="props.canMutate"
                        :count="props.items.length"
                        :controller="props.controller"
                        :ref="
                            (el) =>
                                bindRow(
                                    item.id,
                                    (el as ComponentPublicInstance | null)?.$el ?? null,
                                )
                        "
                        :style="canDrag(index) ? { touchAction: 'none' } : undefined"
                        :class="[
                            canDrag(index) ? 'cursor-grab active:cursor-grabbing' : '',
                            dragId === item.id ? 'relative z-20 shadow-lg' : '',
                        ]"
                        @pointerdown="onPointerDown($event, item.id, index)"
                    />
                </ul>
                <p v-else class="p-4 text-sm text-muted-foreground">
                    {{
                        props.items.length === 0
                            ? 'No items yet.'
                            : 'Nothing queued after the current item.'
                    }}
                </p>
            </card-content>
        </card>
    </section>
</template>
