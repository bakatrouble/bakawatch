// Room video player: videojs-vue VideoPlayer with the HlsVideo adapter. // Playback corrections
arrive imperatively through applyActions.
<script setup lang="ts">
  import { HlsVideo } from 'videojs-vue/media/hls'
  import type { VideoMediaComponent, VideoPlayerHandle } from 'videojs-vue/video/default'
  import { VideoPlayer } from 'videojs-vue/video/default'
  import { computed, onUnmounted, ref, useTemplateRef } from 'vue'
  import type { CaptionChoice, StreamChoice } from '../player/media-choices'
  import type { LocalPlayback, PresenceSnapshot, SyncAction } from '../player/sync'
  import { REMOTE_SEEK_LOCKOUT_MS } from '../player/sync'
  import { extractYouTubeVideoId } from '../player/youtube'
  import { logPlayerTransition } from '../telemetry/events'
  import YoutubeIframePlayer from './YoutubeIframePlayer.vue'

  export interface RoomPlayerApi {
    applyActions: (actions: SyncAction[]) => void
    getLocalState: () => LocalPlayback | null
    getPresenceState: () => PresenceSnapshot | null
    getMediaElement: () => HTMLVideoElement | null
  }

  const props = withDefaults(
    defineProps<{
      src: string
      useHls: boolean
      playbackRate: number
      remoteSeeker?: string | null
      youtubeIframe?: boolean
      sourceUrl?: string
      // Viewer media choices (SYNC-96); each picker hides when its list is empty.
      streams?: StreamChoice[]
      captions?: CaptionChoice[]
      streamId?: string | null
      captionId?: string | null
    }>(),
    { streams: () => [], captions: () => [], streamId: null, captionId: null },
  )

  const emit = defineEmits<{
    (e: 'ready'): void
    (e: 'local-play'): void
    (e: 'local-pause'): void
    (e: 'local-seek', positionSec: number): void
    (e: 'presence-change'): void
    (e: 'seek-preview', active: boolean, targetMs: number | null): void
    (e: 'stream-change' | 'caption-change', id: string | null): void
  }>()

  const player = ref<VideoPlayerHandle | null>(null)
  const youtubePlayer = useTemplateRef<RoomPlayerApi>('youtubePlayer')
  // SYNC-115: IFrame path only for YouTube items (detected on the source URL).
  const youtubeVideoId = computed(() =>
    props.youtubeIframe === true ? extractYouTubeVideoId(props.sourceUrl ?? props.src) : null,
  )
  // The active child: the IFrame player when chosen, else the HLS one.
  const activePlayer = computed<RoomPlayerApi | null>(() => {
    if (youtubeVideoId.value !== null) {
      return youtubePlayer.value
    }
    const handle = player.value
    if (!handle) {
      return null
    }
    return {
      applyActions: (actions: SyncAction[]) => applyToHandle(handle, actions),
      getLocalState: () => localStateOf(handle),
      getPresenceState: () => presenceStateOf(handle),
      getMediaElement: () => mediaElementOf(handle),
    }
  })
  let suppressUntil = 0
  // Buffering/error state for the presence heartbeat (polled, not rendered).
  let buffering = false
  let mediaError: string | null = null
  // Live seek-preview: throttled while scrubbing, debounced on release.
  let lastPreviewSentAt = 0
  let seekEndTimer: number | null = null

  const SEEK_PREVIEW_THROTTLE_MS = 200
  const SEEK_END_DEBOUNCE_MS = 250

  const mediaComponent = computed<VideoMediaComponent | undefined>(() =>
    props.useHls ? (HlsVideo as unknown as VideoMediaComponent) : undefined,
  )

  // In-player pickers (SYNC-96): same choices/callbacks as the removed
  // below-player selects; plain DOM above the bottom bar (no classic
  // video.js Player/Component API on VideoPlayerHandle in v10).
  const hasMediaChoices = computed(() => props.streams.length > 0 || props.captions.length > 0)

  function emitChoice(kind: 'stream-change' | 'caption-change', event: Event): void {
    const value = (event.target as HTMLSelectElement).value
    emit(kind, value === '' ? null : value)
  }

  function isSuppressed(): boolean {
    return Date.now() < suppressUntil
  }

  function mediaElement(): HTMLVideoElement | null {
    const media = player.value?.media as unknown as HTMLVideoElement | null
    return media instanceof HTMLVideoElement ? media : null
  }

  function readTimeSec(): number {
    const time = Number(player.value?.media?.currentTime)
    return Number.isFinite(time) ? time : 0
  }

  function onReady(handle: VideoPlayerHandle): void {
    player.value = handle
    emit('ready')
  }

  function onPlay(): void {
    if (!isSuppressed()) {
      emit('local-play')
    }
    logPlayerTransition('play', readTimeSec())
    emit('presence-change')
  }

  function onPause(): void {
    if (!isSuppressed()) {
      emit('local-pause')
    }
    logPlayerTransition('pause', readTimeSec())
    emit('presence-change')
  }

  function onSeeked(): void {
    if (!isSuppressed()) {
      emit('local-seek', readTimeSec())
    }
    emit('presence-change')
    scheduleSeekEnd()
  }

  function onSeeking(): void {
    const now = Date.now()
    if (now - lastPreviewSentAt < SEEK_PREVIEW_THROTTLE_MS) {
      return
    }
    lastPreviewSentAt = now
    emit('seek-preview', true, Math.max(0, Math.round(readTimeSec() * 1000)))
  }

  function scheduleSeekEnd(): void {
    if (seekEndTimer !== null) {
      window.clearTimeout(seekEndTimer)
    }
    seekEndTimer = window.setTimeout(() => {
      seekEndTimer = null
      lastPreviewSentAt = 0
      emit('seek-preview', false, null)
    }, SEEK_END_DEBOUNCE_MS)
  }

  function onWaiting(): void {
    if (!buffering) {
      logPlayerTransition('loading-start', readTimeSec())
    }
    buffering = true
    emit('presence-change')
  }

  function onStalled(): void {
    if (!buffering) {
      logPlayerTransition('loading-start', readTimeSec())
    }
    buffering = true
    emit('presence-change')
  }

  function onPlaying(): void {
    if (buffering) {
      logPlayerTransition('loading-end', readTimeSec())
    }
    buffering = false
    emit('presence-change')
  }

  function onCanplay(): void {
    if (buffering) {
      logPlayerTransition('loading-end', readTimeSec())
    }
    buffering = false
    emit('presence-change')
  }

  function onLoadstart(): void {
    logPlayerTransition('loading-start', readTimeSec())
    buffering = true
    mediaError = null
  }

  function onMediaError(): void {
    buffering = false
    mediaError = describeError()
    logPlayerTransition('error', readTimeSec(), mediaElement()?.error?.code ?? 0)
    emit('presence-change')
  }

  function describeError(): string {
    const error = mediaElement()?.error ?? null
    if (!error) {
      return 'playback error'
    }
    return typeof error.message === 'string' && error.message !== ''
      ? error.message
      : `code ${error.code}`
  }

  function applyToHandle(handle: VideoPlayerHandle, actions: SyncAction[]): void {
    suppressUntil = Date.now() + REMOTE_SEEK_LOCKOUT_MS
    for (const action of actions) {
      try {
        if (action.kind === 'play') {
          const result = handle.play()
          if (result instanceof Promise) {
            result.catch(() => {})
          }
        } else if (action.kind === 'pause') {
          handle.pause()
        } else if (action.kind === 'seek') {
          const media = handle.media as unknown as { currentTime: number } | null
          if (typeof handle.seek === 'function') {
            handle.seek(action.targetSec)
          } else if (media) {
            media.currentTime = action.targetSec
          }
        } else if (typeof handle.setPlaybackRate === 'function') {
          handle.setPlaybackRate(action.rate)
        } else {
          const media = handle.media as unknown as { playbackRate: number } | null
          if (media) {
            media.playbackRate = action.rate
          }
        }
      } catch {
        // Provider mid-rebuild; the next room:control tick retries.
      }
    }
  }

  function localStateOf(handle: VideoPlayerHandle): LocalPlayback | null {
    const media = handle.media
    if (!media) {
      return null
    }
    const time = Number(media.currentTime)
    if (!Number.isFinite(time)) {
      return null
    }
    return {
      paused: media.paused,
      currentTimeSec: time,
      playbackRate: Number(media.playbackRate) || 1,
    }
  }

  function presenceStateOf(handle: VideoPlayerHandle): PresenceSnapshot | null {
    const media = handle.media
    if (!media) {
      return null
    }
    const time = Number(media.currentTime)
    if (!Number.isFinite(time)) {
      return null
    }
    return {
      paused: media.paused,
      loading: buffering,
      error: mediaError,
      currentTimeMs: Math.max(0, Math.round(time * 1000)),
    }
  }

  function mediaElementOf(handle: VideoPlayerHandle): HTMLVideoElement | null {
    const media = handle.media as unknown as HTMLVideoElement | null
    return media instanceof HTMLVideoElement ? media : null
  }

  function applyActions(actions: SyncAction[]): void {
    const active = activePlayer.value
    if (!active) {
      return
    }
    if (youtubeVideoId.value !== null) {
      active.applyActions(actions)
      return
    }
    const handle = player.value
    if (handle) {
      applyToHandle(handle, actions)
    }
  }

  function getLocalState(): LocalPlayback | null {
    return activePlayer.value?.getLocalState() ?? null
  }

  function getPresenceState(): PresenceSnapshot | null {
    return activePlayer.value?.getPresenceState() ?? null
  }

  function getMediaElement(): HTMLVideoElement | null {
    if (youtubeVideoId.value !== null) {
      return null
    }
    const handle = player.value
    return handle ? mediaElementOf(handle) : null
  }

  onUnmounted(() => {
    if (seekEndTimer !== null) {
      window.clearTimeout(seekEndTimer)
      seekEndTimer = null
    }
  })

  defineExpose({ applyActions, getLocalState, getPresenceState, getMediaElement })
</script>

<template>
  <div
    class="relative h-full min-h-0 w-full overflow-hidden bg-black [&_video]:h-full [&_video]:w-full [&_video]:object-contain"
  >
    <youtube-iframe-player
      v-if="youtubeVideoId !== null"
      ref="youtubePlayer"
      :video-id="youtubeVideoId"
      :playback-rate="props.playbackRate"
      :remote-seeker="props.remoteSeeker"
      @ready="$emit('ready')"
      @local-play="$emit('local-play')"
      @local-pause="$emit('local-pause')"
      @local-seek="$emit('local-seek', $event)"
      @presence-change="$emit('presence-change')"
      @seek-preview="(active, target) => $emit('seek-preview', active, target)"
    />
    <video-player
      v-else
      :src="props.src"
      :media="mediaComponent"
      :playback-rate="props.playbackRate"
      :autoplay="false"
      class="h-full w-full"
      @ready="onReady"
      @play="onPlay"
      @pause="onPause"
      @seeked="onSeeked"
      @seeking="onSeeking"
      @waiting="onWaiting"
      @stalled="onStalled"
      @playing="onPlaying"
      @canplay="onCanplay"
      @loadstart="onLoadstart"
      @error="onMediaError"
    />
    <p
      v-if="props.remoteSeeker"
      class="absolute left-2 top-2 rounded bg-black/70 px-2 py-1 text-xs text-white"
    >
      {{ props.remoteSeeker }}
    </p>
    <div
      v-if="hasMediaChoices"
      class="pointer-events-none absolute inset-x-0 bottom-12 flex justify-end px-3"
    >
      <div class="pointer-events-auto flex items-center gap-2 rounded-lg bg-black/70 px-2 py-1">
        <select
          v-if="props.streams.length > 0"
          class="max-w-28 rounded bg-white/10 px-1 py-1 text-xs text-white hover:bg-white/20"
          aria-label="stream quality"
          :value="props.streamId ?? ''"
          @change="(event) => emitChoice('stream-change', event)"
        >
          <option value="" class="text-black">Auto</option>
          <option v-for="item in props.streams" :key="item.id" :value="item.id" class="text-black">
            {{ item.label }}
          </option>
        </select>
        <select
          v-if="props.captions.length > 0"
          class="max-w-28 rounded bg-white/10 px-1 py-1 text-xs text-white hover:bg-white/20"
          aria-label="caption track"
          :value="props.captionId ?? ''"
          @change="(event) => emitChoice('caption-change', event)"
        >
          <option value="" class="text-black">Default</option>
          <option v-for="item in props.captions" :key="item.id" :value="item.id" class="text-black">
            {{ item.label }}
          </option>
        </select>
      </div>
    </div>
  </div>
</template>
