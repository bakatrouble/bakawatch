// Playlist-import dialog: a modal opened from the panel once its Add Media form // routes a
playlist link to playlist:preview. It cannot be dismissed while the // preview loads, so a late
reply never reopens a cancelled dialog. One checkbox // per entry, checked by default when the entry
is available; duplicates and // unavailable entries are disabled with their reason. Import calls the
REST // import endpoint (POST /api/rooms/:id/playlist/import) with the preview id and // the
selected entry ids. Cancel, the close control, or Escape/overlay dismiss // clears the preview via
controller.clearPreview. Results arrive on the // controller via the client subscription.
<script setup lang="ts">
    import UButton from '@nuxt/ui/components/Button.vue';
    import UModal from '@nuxt/ui/components/Modal.vue';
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

    // The dialog is open while a preview is loading, shown, or failed.
    const open = computed(
        () => previewPending.value || preview.value !== null || previewError.value !== '',
    );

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

    function dismiss(): void {
        selected.value = [];
        props.controller.clearPreview();
    }

    function onOpenChange(next: boolean): void {
        if (!next) {
            dismiss();
        }
    }
</script>

<template>
    <u-modal
        :open="open"
        :dismissible="!previewPending"
        title="Import playlist"
        description="Choose the entries to add to the room playlist."
        @update:open="onOpenChange"
    >
        <template #body>
            <section class="flex flex-col gap-2" aria-label="playlist import">
                <loading-rows
                    v-if="previewPending"
                    label="Loading preview"
                    :rows="2"
                    row-class="h-6"
                />
                <p v-if="previewError !== ''" class="text-xs text-destructive" role="alert">
                    {{ previewError }}
                </p>
                <template v-if="preview">
                    <p v-if="preview.truncated" class="text-xs text-amber-300">
                        Showing the first {{ preview.entries.length }} entries — the list was cut at
                        the import cap<template v-if="preview.totalCount !== null">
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
                        <span class="text-xs text-muted-foreground"
                            >{{ selected.length }} selected</span
                        >
                    </div>
                    <ul v-if="entries.length > 0" class="max-h-80 space-y-1 overflow-y-auto">
                        <li
                            v-for="entry in entries"
                            :key="entry.entryId"
                            class="flex items-center gap-2 text-sm"
                        >
                            <input
                                type="checkbox"
                                :checked="selected.includes(entry.entryId)"
                                :disabled="
                                    entry.duplicate || entry.unavailable !== null || previewPending
                                "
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
                            <span v-if="entry.duplicate" class="meta-muted">
                                already in playlist
                            </span>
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
                        Added {{ importResult.added.length }}, skipped
                        {{ importResult.skipped.length }}, failed
                        {{ importResult.failed.length }}.
                    </p>
                </template>
            </section>
        </template>
        <template v-if="preview" #footer>
            <u-button type="button" color="neutral" variant="subtle" size="sm" @click="dismiss">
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
        </template>
    </u-modal>
</template>
