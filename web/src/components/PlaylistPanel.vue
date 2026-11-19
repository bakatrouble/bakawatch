// Playlist panel (PLAN §2.9): the room playlist from room:snapshot with // ingestStatus badges,
mutation actions for owner/moderator (read-only for // guests), a single-URL add form, and the
inline playlist-import section. // All sends go through the usePlaylist controller prop; snapshot
fan-out // refreshes the list, so the panel emits no change events. Local-file // shares go through
the useLocalShare controller prop.
<script setup lang="ts">
  import {
    CheckIcon,
    CopyIcon,
    EllipsisIcon,
    FileUpIcon,
    GripVerticalIcon,
    LoaderCircleIcon,
    PencilIcon,
    PlayIcon,
    PlusIcon,
    RotateCcwIcon,
    Trash2Icon,
  } from '@lucide/vue'
  import UButton from '@nuxt/ui/components/Button.vue'
  import UDropdownMenu from '@nuxt/ui/components/DropdownMenu.vue'
  import UInput from '@nuxt/ui/components/Input.vue'
  import { computed, ref } from 'vue'
  import { thumbnailFor, usePlaylistDrag } from '../composables/playlistDrag'
  import { isPlaylistLink } from '../composables/playlistImport'
  import type { LocalShareController } from '../composables/useLocalShare'
  import type { PlaylistController, PlaylistSnapshotItem } from '../composables/usePlaylist'
  import PlaylistImportInline from './PlaylistImportInline.vue'

  const { dragFrom, dropAt, onDragStart, onDragOver, onDrop, onDragEnd } = usePlaylistDrag(
    () => props.canMutate,
    (from, to) => props.controller.moveItem(from, to),
  )

  const props = defineProps<{
    items: PlaylistSnapshotItem[]
    canMutate: boolean
    currentIndex: number
    controller: PlaylistController
    share?: LocalShareController | null
  }>()

  const addUrl = ref('')
  const editingId = ref<string | null>(null)
  const draftName = ref('')
  const copiedId = ref<string | null>(null)

  const shareBusy = computed(() => props.share?.sharing.value ?? false)
  const shareError = computed(() => props.share?.shareError.value ?? '')
  const abrBusy = computed(() => props.share?.abrSharing.value ?? false)
  const abrError = computed(() => props.share?.abrError.value ?? '')
  const restoreList = computed(() => props.share?.restoreCandidates.value ?? [])
  const restoreMessage = computed(() => props.share?.restoreNotice.value ?? '')
  const regrantBusy = computed(() => props.share?.regranting.value ?? false)

  const resolvingCount = computed(
    () => props.items.filter((item) => item.ingestStatus === 'resolving').length,
  )

  const importActive = computed(
    () =>
      props.controller.previewPending.value ||
      props.controller.preview.value !== null ||
      props.controller.previewError.value !== '',
  )

  const shareMenuItems = computed(() => [
    {
      label: abrBusy.value ? 'Sharing ABR…' : 'Share ABR set (up to 8 files)',
      disabled: abrBusy.value,
      onSelect: onShareAbr,
    },
  ])

  function onAdd(): void {
    // Playlist links preview inline; single links keep the direct add path.
    if (isPlaylistLink(addUrl.value)) {
      props.controller.requestPreview(addUrl.value)
      return
    }
    if (props.controller.addUrl(addUrl.value)) {
      addUrl.value = ''
    }
  }

  function onShare(): void {
    void props.share?.pickAndShare()
  }

  function onShareAbr(): void {
    void props.share?.pickAndShareAbr()
  }

  function onRegrant(): void {
    void props.share?.regrantAccess()
  }

  function startRename(item: PlaylistSnapshotItem): void {
    editingId.value = item.id
    draftName.value = item.name
  }

  function cancelRename(): void {
    editingId.value = null
    draftName.value = ''
  }

  function saveRename(itemId: string): void {
    if (props.controller.renameItem(itemId, draftName.value)) {
      cancelRename()
    }
  }

  function displayUrl(item: PlaylistSnapshotItem): string {
    return item.sourceUrl !== '' ? item.sourceUrl : item.playableUrl
  }

  function shortUrl(item: PlaylistSnapshotItem): string {
    return displayUrl(item).replace(/^https?:\/\/(www\.)?/, '')
  }

  async function copyUrl(item: PlaylistSnapshotItem): Promise<void> {
    const url = displayUrl(item)
    if (url === '') {
      return
    }
    try {
      await navigator.clipboard.writeText(url)
      copiedId.value = item.id
    } catch {
      copiedId.value = null
    }
  }

  function statusLabel(item: PlaylistSnapshotItem): string {
    if (item.ingestStatus === 'ready') {
      return 'ready'
    }
    if (item.ingestStatus === 'error') {
      return 'error'
    }
    if (item.ingestStatus === 'resolving') {
      return 'Resolving…'
    }
    return item.ingestStatus === '' ? 'unknown' : item.ingestStatus
  }
</script>

<template>
  <section class="flex min-h-0 flex-col gap-2" aria-label="playlist">
    <form v-if="props.canMutate" class="flex flex-col gap-2" @submit.prevent="onAdd">
      <div class="flex items-center">
        <u-input
          v-model="addUrl"
          class="min-w-0 flex-1"
          :ui="{ base: 'rounded-r-none' }"
          type="url"
          placeholder="Media URL"
          aria-label="media url"
        />
        <u-button
          class="-ml-px rounded-l-none"
          type="submit"
          size="sm"
          :disabled="addUrl.trim() === ''"
        >
          <plus-icon class="size-4" aria-hidden="true" />
          Add Media
        </u-button>
      </div>
      <playlist-import-inline v-if="importActive" :controller="props.controller" />
      <div class="flex items-center gap-2">
        <fieldset class="m-0 flex min-w-0 flex-1 items-center border-0 p-0">
          <legend class="sr-only">Share local media</legend>
          <u-button
            class="min-w-0 flex-1 rounded-r-none"
            type="button"
            color="neutral"
            variant="subtle"
            size="sm"
            :disabled="shareBusy || !props.share"
            @click="onShare"
          >
            <file-up-icon class="size-4" aria-hidden="true" />
            {{ shareBusy ? 'Sharing…' : 'Share Local File' }}
          </u-button>
          <u-dropdown-menu
            :items="shareMenuItems"
            :content="{ align: 'end' }"
            :disabled="!props.share || abrBusy"
          >
            <u-button
              class="-ml-px rounded-l-none"
              type="button"
              color="neutral"
              variant="subtle"
              square
              size="sm"
              aria-label="More share options"
              title="More share options"
              :disabled="!props.share || abrBusy"
            >
              <ellipsis-icon class="size-4" aria-hidden="true" />
            </u-button>
          </u-dropdown-menu>
        </fieldset>
      </div>
    </form>
    <p v-if="shareError !== ''" class="text-xs text-destructive" role="alert">{{ shareError }}</p>
    <p v-if="abrError !== ''" class="text-xs text-destructive" role="alert">{{ abrError }}</p>
    <div v-if="props.canMutate && props.share" class="flex flex-col gap-1">
      <div v-if="restoreList.length > 0" class="flex flex-col gap-1">
        <p class="text-xs text-amber-300" role="status">{{ restoreMessage }}</p>
        <ul class="text-xs text-muted-foreground">
          <li v-for="candidate in restoreList" :key="candidate.localMediaId">
            {{ candidate.filename }}
          </li>
        </ul>
        <u-button
          type="button"
          color="neutral"
          variant="outline"
          size="sm"
          :disabled="regrantBusy"
          @click="onRegrant"
        >
          {{ regrantBusy ? 'Re-granting…' : 'Re-grant file access' }}
        </u-button>
      </div>
      <p v-else-if="restoreMessage !== ''" class="text-xs text-amber-300" role="status">
        {{ restoreMessage }}
      </p>
    </div>
    <p v-if="resolvingCount > 0" class="flex items-center gap-1.5 text-xs text-muted-foreground">
      <loader-circle-icon class="size-3.5 animate-spin" aria-hidden="true" />
      Resolving {{ resolvingCount }} new URL…
    </p>
    <ul v-if="props.items.length > 0" class="min-h-0 flex-1 space-y-2 overflow-y-auto pr-0.5">
      <li
        v-for="(item, index) in props.items"
        :key="item.id"
        class="flex items-start gap-1.5 rounded-lg border border-border bg-muted/40 p-2"
        :class="[
          index === props.currentIndex ? 'border-primary/60 ring-1 ring-primary/40' : '',
          dropAt === index && dragFrom !== null && dragFrom !== index ? 'border-primary' : '',
        ]"
        :draggable="props.canMutate"
        @dragstart="onDragStart($event, index)"
        @dragover="onDragOver($event, index)"
        @drop="onDrop($event, index)"
        @dragend="onDragEnd"
      >
        <grip-vertical-icon
          class="mt-1 size-4 shrink-0 text-muted-foreground"
          :class="props.canMutate ? 'cursor-grab active:cursor-grabbing' : ''"
          aria-hidden="true"
        />
        <img
          v-if="thumbnailFor(item.sourceUrl)"
          :src="thumbnailFor(item.sourceUrl) ?? undefined"
          alt=""
          loading="lazy"
          class="h-12 w-20 shrink-0 rounded object-cover"
        >
        <div
          v-else
          class="flex h-12 w-20 shrink-0 items-center justify-center rounded bg-muted text-muted-foreground"
          aria-hidden="true"
        >
          <play-icon class="size-4" />
        </div>
        <div class="min-w-0 flex-1">
          <div class="flex items-center gap-1.5">
            <play-icon
              v-if="index === props.currentIndex"
              class="size-3.5 shrink-0 text-primary"
              aria-hidden="true"
            />
            <u-button
              v-if="props.canMutate"
              class="h-auto min-w-0 flex-1 justify-start truncate p-0 text-left text-sm font-medium"
              variant="link"
              type="button"
              :title="item.name"
              @click="props.controller.selectIndex(index)"
            >
              {{ item.name }}
            </u-button>
            <span v-else class="min-w-0 flex-1 truncate text-sm font-medium" :title="item.name">
              {{ item.name }}
            </span>
            <span
              v-if="item.isLive"
              class="shrink-0 rounded bg-secondary px-1.5 py-0.5 text-[11px] text-secondary-foreground"
            >
              live
            </span>
          </div>
          <div v-if="displayUrl(item) !== ''" class="mt-0.5 flex min-w-0 items-center gap-1">
            <span
              class="min-w-0 flex-1 truncate text-xs text-muted-foreground"
              :title="displayUrl(item)"
            >
              {{ shortUrl(item) }}
            </span>
            <button
              class="shrink-0 rounded p-0.5 text-muted-foreground hover:text-foreground"
              type="button"
              aria-label="Copy media URL"
              :title="copiedId === item.id ? 'Copied' : 'Copy media URL'"
              @click="copyUrl(item)"
            >
              <check-icon v-if="copiedId === item.id" class="size-3.5" aria-hidden="true" />
              <copy-icon v-else class="size-3.5" aria-hidden="true" />
            </button>
          </div>
          <p v-if="item.ingestError" class="mt-0.5 break-words text-xs text-destructive">
            {{ item.ingestError }}
          </p>
          <p
            v-else-if="item.ingestStatus !== 'ready'"
            class="mt-0.5 flex items-center gap-1 text-xs text-muted-foreground"
          >
            <loader-circle-icon
              v-if="item.ingestStatus === 'resolving'"
              class="size-3 animate-spin"
              aria-hidden="true"
            />
            {{ statusLabel(item) }}
          </p>
          <form
            v-if="props.canMutate && editingId === item.id"
            class="mt-1.5 flex gap-1.5"
            @submit.prevent="saveRename(item.id)"
          >
            <u-input
              v-model="draftName"
              class="h-7 min-w-0 flex-1 text-sm"
              type="text"
              aria-label="new name"
            />
            <u-button class="h-7 px-2 text-xs" type="submit" size="sm">Save</u-button>
            <u-button
              class="h-7 px-2 text-xs"
              type="button"
              color="neutral"
              variant="subtle"
              size="sm"
              @click="cancelRename"
            >
              Cancel
            </u-button>
          </form>
        </div>
        <div v-if="props.canMutate" class="flex shrink-0 flex-col gap-0.5">
          <u-button
            v-if="item.ingestStatus === 'error'"
            class="size-6 text-muted-foreground hover:text-foreground"
            type="button"
            color="neutral"
            variant="ghost"
            square
            aria-label="retry"
            title="Retry"
            @click="props.controller.retryItem(item.id)"
          >
            <rotate-ccw-icon class="size-3.5" aria-hidden="true" />
          </u-button>
          <u-button
            class="size-6 text-muted-foreground hover:text-foreground"
            type="button"
            color="neutral"
            variant="ghost"
            square
            aria-label="rename"
            title="Rename"
            @click="startRename(item)"
          >
            <pencil-icon class="size-3.5" aria-hidden="true" />
          </u-button>
          <u-button
            class="size-6"
            type="button"
            color="error"
            variant="ghost"
            square
            aria-label="remove"
            title="Remove"
            @click="props.controller.removeItem(item.id)"
          >
            <trash2-icon class="size-3.5" aria-hidden="true" />
          </u-button>
        </div>
      </li>
    </ul>
    <p v-else class="text-sm text-muted-foreground">No items yet.</p>
  </section>
</template>
