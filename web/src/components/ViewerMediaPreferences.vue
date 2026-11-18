// Viewer stream/caption pickers (SYNC-96): presentational selects fed by the // viewer-preferences
composable. Hidden entirely when the current item has // neither stream variants nor caption tracks.
<script setup lang="ts">
  import type { CaptionChoice, StreamChoice } from '../player/media-choices'

  const props = defineProps<{
    streams: StreamChoice[]
    captions: CaptionChoice[]
    streamId: string | null
    captionId: string | null
  }>()

  const emit = defineEmits<{
    (e: 'stream-change', id: string | null): void
    (e: 'caption-change', id: string | null): void
  }>()

  function onStream(event: Event): void {
    const value = (event.target as HTMLSelectElement).value
    emit('stream-change', value === '' ? null : value)
  }

  function onCaption(event: Event): void {
    const value = (event.target as HTMLSelectElement).value
    emit('caption-change', value === '' ? null : value)
  }
</script>

<template>
  <div
    v-if="props.streams.length > 0 || props.captions.length > 0"
    class="mt-2 flex flex-wrap items-center gap-3 rounded-xl border border-border bg-card px-3 py-2"
  >
    <label
      v-if="props.streams.length > 0"
      class="flex items-center gap-2 text-xs text-muted-foreground"
    >
      Quality
      <select
        class="rounded border border-border bg-muted px-2 py-1 text-xs text-card-foreground"
        :value="props.streamId ?? ''"
        aria-label="stream quality"
        @change="onStream"
      >
        <option value="">Auto</option>
        <option v-for="stream in props.streams" :key="stream.id" :value="stream.id">
          {{ stream.label }}
        </option>
      </select>
    </label>
    <label
      v-if="props.captions.length > 0"
      class="flex items-center gap-2 text-xs text-muted-foreground"
    >
      Captions
      <select
        class="rounded border border-border bg-muted px-2 py-1 text-xs text-card-foreground"
        :value="props.captionId ?? ''"
        aria-label="caption track"
        @change="onCaption"
      >
        <option value="">Default</option>
        <option v-for="track in props.captions" :key="track.id" :value="track.id">
          {{ track.label }}
        </option>
      </select>
    </label>
  </div>
</template>
