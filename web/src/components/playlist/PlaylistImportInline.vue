// Inline playlist-import section: rendered under the panel's // Add Media form once it routes a
playlist link to playlist:preview. One // checkbox per entry, checked by default when the entry is
available; // duplicates and unavailable entries are disabled with their reason. Import // sends
playlist:import with the preview id and the selected entry ids; // Cancel (or a finished import's
dismiss) clears the section via // controller.clearPreview. Results arrive on the controller via the
W03 // client subscription.
<script setup lang="ts">
    import UButton from '@nuxt/ui/components/Button.vue';
    import { computed, ref, watch } from 'vue';
    import { selectableEntryIds, toggleSelected } from '../../composables/playlistImport';
    import type { PlaylistController } from '../../composables/usePlaylist';
    import LoadingRows from '../common/LoadingRows.vue';

    const props = defineProps<{ controller: PlaylistController }>();

    const selected = ref<string[]>([]);

    // Top-level refs unwrap in the template; the controller object itself is
    // not reactive, so alias them here instead of reaching through it there.
    const preview = props.controller.preview;
    const previewPending = props.controller.previewPending;
    const previewError = props.controller.previewError;
    const importResult = props.controller.importResult;
    const importPending = props.controller.importPending;
    const importError = props.controller.importError;

    const entries = computed(() => preview.value?.entries ?? []);

    // A fresh preview checks every entry that can be imported.
    watch(
        () => preview.value?.previewId,
        () => {
            selected.value = selectableEntryIds(entries.value);
        },
    );

    function selectAllEntries(): void {
        selected.value = selectableEntryIds(entries.value);
    }

    function onToggle(entryId: string, event: Event): void {
        const input = event.target as HTMLInputElement | null;
        selected.value = toggleSelected(selected.value, entryId, input?.checked ?? false);
    }

    async function onImport(): Promise<void> {
        if (!preview.value) {
            return;
        }
        await props.controller.confirmImport(preview.value.previewId, [...selected.value]);
    }

    function onCancel(): void {
        selected.value = [];
        props.controller.clearPreview();
    }
</script>

<template>
    <section class="field-stack" aria-label="playlist import">
        <loading-rows v-if="previewPending" label="Loading preview" :rows="2" row-class="h-6" />
        <p v-if="previewError !== ''" class="text-xs text-destructive" role="alert">
            {{ previewError }}
        </p>
        <template v-if="preview">
            <p v-if="preview.truncated" class="text-xs text-amber-300">
                Showing the first {{ preview.entries.length }} entries — the list was cut at the
                import cap<template v-if="preview.totalCount !== null">
                    of {{ preview.totalCount }}</template
                >.
            </p>
            <div class="row-2">
                <u-button
                    type="button"
                    color="neutral"
                    variant="subtle"
                    size="sm"
                    @click="selectAllEntries"
                >
                    Select all
                </u-button>
                <span class="text-xs text-muted-foreground">{{ selected.length }} selected</span>
            </div>
            <ul v-if="entries.length > 0" class="max-h-48 space-y-1 overflow-y-auto">
                <li
                    v-for="entry in entries"
                    :key="entry.entryId"
                    class="flex items-center gap-2 text-sm"
                >
                    <input
                        type="checkbox"
                        :checked="selected.includes(entry.entryId)"
                        :disabled="entry.duplicate || entry.unavailable !== null || previewPending"
                        :aria-label="entry.title"
                        @change="onToggle(entry.entryId, $event)"
                    >
                    <img
                        v-if="entry.thumbnailUrl !== null"
                        :src="entry.thumbnailUrl"
                        alt=""
                        class="h-8 w-14 shrink-0 rounded object-cover"
                    >
                    <span class="min-w-0 flex-1 truncate" :title="entry.title">{{
                        entry.title
                    }}</span>
                    <span v-if="entry.duplicate" class="meta-muted"> already in playlist </span>
                    <span v-else-if="entry.unavailable !== null" class="meta-muted">
                        {{ entry.unavailable }}
                    </span>
                </li>
            </ul>
            <p v-else class="text-sm text-muted-foreground">No entries found.</p>
            <p v-if="importError !== ''" class="text-xs text-destructive" role="alert">
                {{ importError }}
            </p>
            <p v-if="importResult" class="text-xs text-muted-foreground" role="status">
                Added {{ importResult.added.length }}, skipped {{ importResult.skipped.length }},
                failed
                {{ importResult.failed.length }}.
            </p>
            <div class="flex justify-end gap-2">
                <u-button
                    type="button"
                    color="neutral"
                    variant="subtle"
                    size="sm"
                    @click="onCancel"
                >
                    Cancel
                </u-button>
                <u-button
                    type="button"
                    size="sm"
                    :disabled="selected.length === 0 || importPending"
                    @click="onImport"
                >
                    {{ importPending ? 'Importing…' : `Import (${selected.length})` }}
                </u-button>
            </div>
        </template>
    </section>
</template>
