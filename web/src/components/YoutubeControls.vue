// Bottom control bar for the YouTube IFrame player (SYNC-115). Our own // controls cover the
standard features (play/pause, seek, volume/mute, // speed, captions, fullscreen) while the YouTube
chrome stays hidden // (controls=0). The parent pins this bar to the lower part of the player //
box; the top strip stays clear for YouTube branding, title and links.
<script setup lang="ts">
  import {
    Captions,
    CaptionsOff,
    Maximize,
    Minimize,
    Pause,
    Play,
    Volume2,
    VolumeX,
  } from '@lucide/vue'
  import { computed, ref, watch } from 'vue'

  export interface CaptionTrack {
    code: string
    name: string
  }

  const props = defineProps<{
    playing: boolean
    currentSec: number
    durationSec: number
    volume: number
    muted: boolean
    playbackRate: number
    availableRates: number[]
    captionTracks: CaptionTrack[]
    captionSelected: string | null
    isFullscreen: boolean
  }>()

  const emit = defineEmits<{
    (e: 'play'): void
    (e: 'pause'): void
    (e: 'scrub', targetSec: number): void
    (e: 'seek', targetSec: number): void
    (e: 'volume', level: number): void
    (e: 'toggle-mute'): void
    (e: 'rate', rate: number): void
    (e: 'caption', code: string | null): void
    (e: 'toggle-fullscreen'): void
  }>()

  // Slider drag state: while scrubbing the bar shows the drag target, not
  // the polled playhead, and only the change event commits a seek.
  const scrubbing = ref(false)
  const scrubValue = ref(0)

  watch(
    () => props.currentSec,
    (sec) => {
      if (!scrubbing.value) {
        scrubValue.value = sec
      }
    },
    { immediate: true },
  )

  const sliderMax = computed(() => Math.max(0, Math.floor(props.durationSec)))
  const timeLabel = computed(
    () => `${formatTime(scrubValue.value)} / ${formatTime(props.durationSec)}`,
  )
  const captionValue = computed(() => props.captionSelected ?? 'off')

  function formatTime(sec: number): string {
    if (!Number.isFinite(sec) || sec < 0) {
      return '0:00'
    }
    const total = Math.floor(sec)
    const minutes = Math.floor(total / 60)
    const seconds = total % 60
    return `${minutes}:${seconds.toString().padStart(2, '0')}`
  }

  function onScrubInput(event: Event): void {
    const value = Number((event.target as HTMLInputElement).value)
    if (!Number.isFinite(value)) {
      return
    }
    scrubbing.value = true
    scrubValue.value = value
    emit('scrub', value)
  }

  function onScrubCommit(event: Event): void {
    const value = Number((event.target as HTMLInputElement).value)
    scrubbing.value = false
    if (Number.isFinite(value)) {
      emit('seek', value)
    }
  }

  function onVolumeInput(event: Event): void {
    const level = Number((event.target as HTMLInputElement).value)
    if (Number.isFinite(level)) {
      emit('volume', Math.min(100, Math.max(0, Math.round(level))))
    }
  }
  function onRateSelect(event: Event): void {
    const rate = Number((event.target as HTMLSelectElement).value)
    if (Number.isFinite(rate) && rate > 0) {
      emit('rate', rate)
    }
  }

  function onCaptionSelect(event: Event): void {
    const value = (event.target as HTMLSelectElement).value
    emit('caption', value === 'off' ? null : value)
  }
</script>

<template>
  <div
    class="pointer-events-auto flex w-full flex-wrap items-center gap-x-2 gap-y-1 bg-gradient-to-t from-black/85 to-black/20 px-2 pb-1.5 pt-6 text-white"
    role="toolbar"
    aria-label="player controls"
  >
    <button
      type="button"
      class="rounded p-1.5 hover:bg-white/15"
      :aria-label="props.playing ? 'Pause' : 'Play'"
      @click="props.playing ? emit('pause') : emit('play')"
    >
      <pause v-if="props.playing" class="h-5 w-5" />
      <play v-else class="h-5 w-5" />
    </button>
    <span class="min-w-24 text-xs tabular-nums text-white/90">
      {{ timeLabel }}
    </span>
    <input
      type="range"
      class="min-w-24 flex-1 accent-white"
      aria-label="seek"
      :min="0"
      :max="sliderMax"
      :step="1"
      :value="scrubValue"
      @input="onScrubInput"
      @change="onScrubCommit"
    >
    <button
      type="button"
      class="rounded p-1.5 hover:bg-white/15"
      :aria-label="props.muted ? 'Unmute' : 'Mute'"
      @click="emit('toggle-mute')"
    >
      <volume-x v-if="props.muted" class="h-5 w-5" />
      <volume-2 v-else class="h-5 w-5" />
    </button>
    <input
      type="range"
      class="w-20 accent-white"
      aria-label="volume"
      :min="0"
      :max="100"
      :step="1"
      :value="props.muted ? 0 : props.volume"
      @input="onVolumeInput"
    >
    <select
      class="rounded bg-white/10 px-1 py-1 text-xs text-white hover:bg-white/20"
      aria-label="playback speed"
      :value="props.playbackRate"
      @change="onRateSelect"
    >
      <option v-for="rate in props.availableRates" :key="rate" :value="rate" class="text-black">
        {{ rate }}x
      </option>
    </select>
    <span class="flex items-center gap-1">
      <captions-off v-if="props.captionSelected === null" class="h-5 w-5 text-white/70" />
      <captions v-else class="h-5 w-5" />
      <select
        class="max-w-28 rounded bg-white/10 px-1 py-1 text-xs text-white hover:bg-white/20"
        aria-label="caption track"
        :value="captionValue"
        @change="onCaptionSelect"
      >
        <option value="off" class="text-black">CC off</option>
        <option
          v-for="track in props.captionTracks"
          :key="track.code"
          :value="track.code"
          class="text-black"
        >
          {{ track.name }}
        </option>
      </select>
    </span>
    <button
      type="button"
      class="rounded p-1.5 hover:bg-white/15"
      :aria-label="props.isFullscreen ? 'Exit fullscreen' : 'Fullscreen'"
      @click="emit('toggle-fullscreen')"
    >
      <minimize v-if="props.isFullscreen" class="h-5 w-5" />
      <maximize v-else class="h-5 w-5" />
    </button>
  </div>
</template>
