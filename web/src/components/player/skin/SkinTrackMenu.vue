// Searchable audio/caption track menu (SYNC-154/156). Lists the player // store's tracks in server
order (never re-sorted here), filters by label // and language code, keeps arrow-key navigation
through the native menu // items, and shows an empty state. Audio switches stay per-viewer (an //
hls.js track switch); the room playback state never changes.
<script setup lang="ts">
  import { selectAudioTrack, selectTextTrack, type VideoPlayerStore } from '@videojs/html'
  import { computed, nextTick, onBeforeUnmount, onMounted, ref } from 'vue'
  import { filterTracks } from '../../../player/track-filter'

  interface MenuEntry {
    id: string
    label: string
    language: string | null
    badge: string | null
  }

  interface PlayerHost extends HTMLElement {
    readonly store: VideoPlayerStore
  }

  // `publishMenuOptionState` is protected in the packaged types; the runtime
  // method keeps the submenu trigger hint (current value) working.
  interface OptionPublisher {
    publishMenuOptionState(
      disabled: boolean,
      hidden: boolean,
      availability: 'available' | 'unavailable' | 'unsupported',
    ): void
  }

  const props = defineProps<{
    kind: 'audio' | 'captions'
  }>()

  const OFF_ID = 'off'
  const query = ref('')
  const entries = ref<MenuEntry[]>([])
  const selectedId = ref('')
  const rootRef = ref<HTMLElement | null>(null)
  const groupRef = ref<HTMLElement | null>(null)
  let unsubscribe: (() => void) | null = null

  // Store order is the server order (manifest alternates / track elements
  // are built from it); the filter never re-sorts.
  const filtered = computed(() => filterTracks(entries.value, query.value))
  const showEmpty = computed(() => query.value.trim() !== '' && filtered.value.length === 0)

  function readEntries(): { list: MenuEntry[]; selected: string } {
    const host = rootRef.value?.closest('video-player') as unknown as PlayerHost | null
    const store = host?.store ?? null
    if (!store) {
      return { list: [], selected: '' }
    }
    try {
      if (props.kind === 'audio') {
        const audio = selectAudioTrack(store.state)
        const list = (audio?.audioTrackList ?? []).map((track) => ({
          id: track.id,
          label: track.label !== '' ? track.label : (track.language ?? 'Audio'),
          language: track.language ?? null,
          badge: null,
        }))
        const selected = (audio?.audioTrackList ?? []).find((track) => track.enabled)
        return { list, selected: selected?.id ?? '' }
      }
      const text = selectTextTrack(store.state)
      const tracks = (text?.textTrackList ?? []).filter(
        (track) => track.kind === 'captions' || track.kind === 'subtitles',
      )
      const counts = new Map<string, number>()
      for (const track of tracks) {
        counts.set(track.label, (counts.get(track.label) ?? 0) + 1)
      }
      const list: MenuEntry[] = [
        { id: OFF_ID, label: 'Off', language: null, badge: null },
        ...tracks.map((track) => ({
          id: track.id,
          label: track.label,
          language: track.language ?? null,
          badge:
            (counts.get(track.label) ?? 0) > 1 ? (track.kind === 'captions' ? 'CC' : 'SUB') : null,
        })),
      ]
      const showing = tracks.find((track) => track.mode === 'showing')
      return { list, selected: showing?.id ?? OFF_ID }
    } catch {
      return { list: [], selected: '' }
    }
  }

  function publishAvailability(): void {
    const group = groupRef.value as unknown as OptionPublisher | null
    if (!group || typeof group.publishMenuOptionState !== 'function') {
      return
    }
    // Mirrors the packaged groups: the Audio trigger hides unless several
    // renditions exist; Captions hides only with zero tracks.
    const trackCount = props.kind === 'audio' ? entries.value.length : entries.value.length - 1
    const available = trackCount > (props.kind === 'audio' ? 1 : 0)
    group.publishMenuOptionState(!available, !available, available ? 'available' : 'unavailable')
  }

  function refresh(): void {
    const next = readEntries()
    entries.value = next.list
    selectedId.value = next.selected
    void nextTick().then(() => publishAvailability())
  }

  function onValueChange(event: Event): void {
    const next = (event as CustomEvent<{ value: string }>).detail?.value ?? ''
    const host = rootRef.value?.closest('video-player') as unknown as PlayerHost | null
    const store = host?.store
    if (!store) {
      return
    }
    try {
      if (props.kind === 'audio') {
        selectAudioTrack(store.state)?.selectAudioTrack(next)
      } else {
        selectTextTrack(store.state)?.selectSubtitlesTrack(next === OFF_ID ? null : next)
      }
    } catch {
      // Engine mid-rebuild; the next store update retries.
    }
  }

  function focusItem(index: number): void {
    const item = rootRef.value?.querySelectorAll('.media-menu-radio-item').item(index)
    if (item instanceof HTMLElement) {
      item.focus()
    }
  }

  function onSearchKeydown(event: KeyboardEvent): void {
    if (event.key === 'ArrowDown') {
      event.preventDefault()
      event.stopPropagation()
      focusItem(0)
    } else if (event.key === 'Escape' && query.value !== '') {
      // First Escape clears the filter; the open menu keeps focus.
      event.stopPropagation()
      query.value = ''
    }
  }

  function onListKeydown(event: KeyboardEvent): void {
    const target = event.target
    if (!(target instanceof HTMLElement) || target.tagName !== 'MEDIA-MENU-RADIO-ITEM') {
      return
    }
    const items = [...(rootRef.value?.querySelectorAll('.media-menu-radio-item') ?? [])]
    const at = items.indexOf(target)
    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault()
      event.stopPropagation()
      const next =
        event.key === 'ArrowDown'
          ? items[(at + 1) % items.length]
          : items[(at - 1 + items.length) % items.length]
      if (next instanceof HTMLElement) {
        next.focus()
      }
    } else if (event.key === 'Home' || event.key === 'End') {
      event.preventDefault()
      event.stopPropagation()
      const edge = event.key === 'Home' ? items[0] : items[items.length - 1]
      if (edge instanceof HTMLElement) {
        edge.focus()
      }
    }
  }

  onMounted(() => {
    const host = rootRef.value?.closest('video-player') as unknown as PlayerHost | null
    if (host) {
      try {
        unsubscribe = host.store.subscribe(refresh)
      } catch {
        unsubscribe = null
      }
    }
    refresh()
  })

  onBeforeUnmount(() => {
    if (unsubscribe) {
      try {
        unsubscribe()
      } catch {
        // Already torn down.
      }
      unsubscribe = null
    }
  })
</script>

<template>
  <div ref="rootRef" class="skin-track-menu">
    <input
      v-model="query"
      type="search"
      class="media-menu-search mx-2 mb-1 rounded-md bg-white/10 px-2 py-1.5 text-sm outline-none placeholder:text-white/50 focus:bg-white/15"
      placeholder="Search tracks"
      aria-label="Search tracks"
      @keydown="onSearchKeydown"
    >
    <media-menu-radio-group
      ref="groupRef"
      class="media-menu-radio-group flex flex-col gap-[calc(var(--media-spacing)*0.5)]"
      :value="selectedId"
      @value-change="onValueChange"
    >
      <media-menu-radio-item
        v-for="entry in filtered"
        :key="entry.id"
        class="media-menu-radio-item"
        :value="entry.id"
        @keydown="onListKeydown"
      >
        <span>
          <span data-part="label">{{ entry.label }}</span>
          <span v-if="entry.badge" data-part="badge" class="media-menu-badge">{{
            entry.badge
          }}</span>
        </span>
        <media-menu-item-indicator force-mount class="media-menu-item-indicator">
          <media-icon name="check" class="media-menu-radio-item-icon"> </media-icon>
        </media-menu-item-indicator>
      </media-menu-radio-item>
    </media-menu-radio-group>
    <div v-if="showEmpty" class="px-4 py-2 text-sm text-muted-foreground">
      No tracks match this search.
    </div>
    <div v-else-if="entries.length === 0" class="px-4 py-2 text-sm text-muted-foreground">
      No tracks available.
    </div>
  </div>
</template>
