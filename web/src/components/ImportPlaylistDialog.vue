// Import-playlist dialog (PLAN §2.9): paste a playlist URL, preview the // entries over WS, check
the ones to import, and read the per-entry result. // One checkbox per entry, checked by default
when the entry is available; // duplicates are disabled with an "already in playlist" badge,
unavailable // entries are disabled with their reason. Sends go through the controller // prop
(playlist:preview / playlist:import); results arrive on the same // controller via the W03 client
subscription.
<script setup lang="ts">
  import { computed, ref, watch } from 'vue'
  import { Badge as UiBadge } from '@/components/ui/badge'
  import { Button as UiButton } from '@/components/ui/button'
  import { Checkbox as UiCheckbox } from '@/components/ui/checkbox'
  import {
    Dialog as UiDialog,
    DialogContent as UiDialogContent,
    DialogTitle as UiDialogTitle,
  } from '@/components/ui/dialog'
  import { Input as UiInput } from '@/components/ui/input'
  import type { PlaylistController } from '../composables/usePlaylist'

  const props = defineProps<{ controller: PlaylistController }>()

  const emit = defineEmits<{ close: [] }>()

  const url = ref('')
  const selected = ref<string[]>([])

  // Top-level refs unwrap in the template; the controller object itself is
  // not reactive, so alias them here instead of reaching through it there.
  const preview = props.controller.preview
  const previewPending = props.controller.previewPending
  const previewError = props.controller.previewError
  const importResult = props.controller.importResult
  const importPending = props.controller.importPending
  const importError = props.controller.importError

  const entries = computed(() => preview.value?.entries ?? [])

  const selectableIds = computed(() =>
    entries.value.filter((entry) => !entry.duplicate && !entry.unavailable).map((e) => e.entryId),
  )

  // A fresh preview checks every entry that can be imported (PLAN §2.9).
  watch(
    () => preview.value?.previewId,
    () => {
      selected.value = [...selectableIds.value]
    },
  )

  function titleFor(entryId: string): string {
    return entries.value.find((entry) => entry.entryId === entryId)?.title ?? entryId
  }

  function selectAll(): void {
    selected.value = [...selectableIds.value]
  }

  function clearAll(): void {
    selected.value = []
  }

  // Reka checkboxes hold a single boolean, not a group array like a
  // native input, so membership is toggled by hand (same behavior).
  function toggleEntry(entryId: string, checked: boolean | 'indeterminate'): void {
    if (checked === true) {
      if (!selected.value.includes(entryId)) {
        selected.value.push(entryId)
      }
    } else {
      selected.value = selected.value.filter((id) => id !== entryId)
    }
  }

  function onOpenChange(open: boolean): void {
    if (!open) {
      emit('close')
    }
  }

  function onPreview(): void {
    props.controller.requestPreview(url.value)
  }

  function onImport(): void {
    if (!preview.value) {
      return
    }
    props.controller.confirmImport(preview.value.previewId, [...selected.value])
  }

  function formatDuration(seconds: number | null): string {
    if (seconds === null) {
      return ''
    }
    const total = Math.max(0, Math.floor(seconds))
    const minutes = Math.floor(total / 60)
    const rest = total % 60
    return `${minutes}:${rest.toString().padStart(2, '0')}`
  }
</script>

<template>
  <ui-dialog :open="true" @update:open="onOpenChange">
    <ui-dialog-content
      class="max-h-[80vh] overflow-y-auto sm:max-w-lg"
      aria-label="import playlist"
    >
      <ui-dialog-title class="text-lg font-semibold">Import playlist</ui-dialog-title>
      <form class="mb-2 flex gap-2" @submit.prevent="onPreview">
        <ui-input
          v-model="url"
          class="min-w-0 flex-1 rounded border border-gray-600 bg-gray-800 px-2 py-1"
          type="url"
          placeholder="Playlist URL"
          aria-label="playlist url"
        />
        <ui-button
          class="rounded bg-gray-700 px-3 py-1 disabled:opacity-50"
          type="submit"
          :disabled="previewPending || url.trim() === ''"
        >
          Preview
        </ui-button>
      </form>
      <p v-if="previewError !== ''" class="mb-2 text-sm text-red-400">{{ previewError }}</p>
      <p v-if="importError !== ''" class="mb-2 text-sm text-red-400">{{ importError }}</p>
      <div v-if="preview">
        <p v-if="preview.truncated" class="mb-2 text-sm text-yellow-400">
          Showing the first {{ preview.entries.length }} entries — the list was cut at the import
          cap<template v-if="preview.totalCount !== null"> of {{ preview.totalCount }}</template>.
        </p>
        <div v-if="!importResult" class="mb-2 flex gap-2 text-xs">
          <ui-button class="rounded bg-gray-700 px-2 py-1" type="button" @click="selectAll">
            Select all
          </ui-button>
          <ui-button class="rounded bg-gray-700 px-2 py-1" type="button" @click="clearAll">
            Clear
          </ui-button>
          <span class="self-center text-gray-400">{{ selected.length }} selected</span>
        </div>
        <ul v-if="entries.length > 0" class="mb-3 space-y-1">
          <li v-for="entry in entries" :key="entry.entryId" class="flex items-center gap-2 text-sm">
            <ui-checkbox
              :model-value="selected.includes(entry.entryId)"
              :disabled="entry.duplicate || entry.unavailable !== null || previewPending"
              :aria-label="entry.title"
              @update:model-value="toggleEntry(entry.entryId, $event)"
            />
            <span class="min-w-0 flex-1 truncate" :title="entry.title">
              {{ entry.title }}
              <span v-if="entry.durationSeconds !== null" class="text-gray-500">
                · {{ formatDuration(entry.durationSeconds) }}
              </span>
            </span>
            <ui-badge v-if="entry.duplicate" class="shrink-0 rounded bg-gray-700 px-1 text-xs">
              already in playlist
            </ui-badge>
            <ui-badge
              v-else-if="entry.unavailable !== null"
              class="shrink-0 rounded bg-gray-700 px-1 text-xs"
            >
              {{ entry.unavailable }}
            </ui-badge>
            <ui-badge v-else-if="entry.isLive" class="shrink-0 rounded bg-gray-700 px-1 text-xs">
              live
            </ui-badge>
          </li>
        </ul>
        <p v-else class="mb-3 text-sm text-gray-400">No entries found.</p>
        <div v-if="!importResult" class="flex justify-end gap-2">
          <ui-button class="rounded bg-gray-700 px-3 py-1" type="button" @click="emit('close')">
            Cancel
          </ui-button>
          <ui-button
            class="rounded bg-blue-700 px-3 py-1 disabled:opacity-50"
            type="button"
            :disabled="selected.length === 0 || importPending"
            @click="onImport"
          >
            {{ importPending ? 'Importing…' : `Import (${selected.length})` }}
          </ui-button>
        </div>
        <div v-if="importResult" class="text-sm">
          <h3 class="font-semibold">Import result</h3>
          <p class="mt-1">Added ({{ importResult.added.length }}):</p>
          <ul v-if="importResult.added.length > 0" class="ml-4 list-disc text-gray-300">
            <li v-for="entryId in importResult.added" :key="entryId">{{ titleFor(entryId) }}</li>
          </ul>
          <p v-if="importResult.skipped.length > 0" class="mt-1">
            Skipped ({{ importResult.skipped.length }}):
          </p>
          <ul v-if="importResult.skipped.length > 0" class="ml-4 list-disc text-gray-300">
            <li v-for="issue in importResult.skipped" :key="issue.entryId">
              {{ titleFor(issue.entryId) }} ({{ issue.reason }})
            </li>
          </ul>
          <p v-if="importResult.failed.length > 0" class="mt-1">
            Failed ({{ importResult.failed.length }}):
          </p>
          <ul v-if="importResult.failed.length > 0" class="ml-4 list-disc text-gray-300">
            <li v-for="issue in importResult.failed" :key="issue.entryId">
              {{ titleFor(issue.entryId) }} ({{ issue.reason }})
            </li>
          </ul>
          <div class="mt-2 flex justify-end">
            <ui-button class="rounded bg-gray-700 px-3 py-1" type="button" @click="emit('close')">
              Done
            </ui-button>
          </div>
        </div>
      </div>
      <div v-else-if="!previewPending" class="flex justify-end">
        <ui-button class="rounded bg-gray-700 px-3 py-1" type="button" @click="emit('close')">
          Close
        </ui-button>
      </div>
    </ui-dialog-content>
  </ui-dialog>
</template>
