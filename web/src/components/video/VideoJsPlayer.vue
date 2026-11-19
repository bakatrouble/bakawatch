// Hand-rolled video.js v8 wrapper (replaces videojs-vue): classic player // on a video element, HLS
through bundled VHS, two ControlBar MenuButtons // (quality, captions). Emits the playback signals
RoomPlayer maps upward.
<script setup lang="ts">
  import videojs from 'video.js'
  import 'video.js/dist/video-js.css'
  import type Player from 'video.js/dist/types/player'
  import type HtmlTrackElement from 'video.js/dist/types/tracks/html-track-element'
  import 'videojs-contrib-quality-levels'
  import { onBeforeUnmount, onMounted, ref, watch } from 'vue'
  import type { CaptionChoice, StreamChoice } from '../../player/media-choices'
  import {
    heightForStreamId,
    type PinnableLevelList,
    pinQualityLevel,
  } from '../../player/videojs-choices'
  import { useVideoJsControls } from './useVideoJsControls'
  import { ensurePickerComponents } from './videojs-menus'

  export interface VideoJsPlayerApi {
    play: () => void
    pause: () => void
    seek: (targetSec: number) => void
    setPlaybackRate: (rate: number) => void
    paused: () => boolean
    currentTimeSec: () => number
    playbackRateValue: () => number
    getMediaElement: () => HTMLVideoElement | null
  }

  const props = withDefaults(
    defineProps<{
      src: string
      useHls: boolean
      playbackRate: number
      streams?: StreamChoice[]
      captions?: CaptionChoice[]
      streamId?: string | null
      captionId?: string | null
      // MIME type for extensionless sources (local-file range route);
      // null leaves source selection exactly as before.
      mimeType?: string | null
    }>(),
    {
      streams: () => [],
      captions: () => [],
      streamId: null,
      captionId: null,
      mimeType: null,
    },
  )

  const emit = defineEmits<{
    (e: 'ready'): void
    (e: 'play'): void
    (e: 'pause'): void
    (e: 'seeking'): void
    (e: 'seeked'): void
    (e: 'waiting'): void
    (e: 'stalled'): void
    (e: 'playing'): void
    (e: 'canplay'): void
    (e: 'loadstart'): void
    (e: 'timeupdate'): void
    (e: 'ended'): void
    (e: 'error'): void
    (e: 'stream-change', id: string | null): void
    (e: 'caption-change', id: string | null): void
    (e: 'autoplay-blocked'): void
  }>()

  // The quality-level list the HLS engine (VHS) populates after the
  // manifest loads (documented videojs-contrib-quality-levels API:
  // player.qualityLevels() is array-like, selectedIndex is -1 when none).
  interface EngineQualityList extends PinnableLevelList {
    readonly selectedIndex: number
    on: (type: string, listener: () => void) => void
  }

  type EnginePlayer = Player & {
    qualityLevels?: () => EngineQualityList
  }

  const videoRef = ref<HTMLVideoElement | null>(null)
  let player: EnginePlayer | null = null
  let remoteTracks: HtmlTrackElement[] = []
  let ready = false

  function engineLevels(): EngineQualityList | null {
    if (!player || typeof player.qualityLevels !== 'function') {
      return null
    }
    try {
      return player.qualityLevels() ?? null
    } catch {
      return null
    }
  }

  // Pin the engine rendition matching the chosen stream (auto releases
  // all levels so ABR decides again).
  function applyQualityPin(): void {
    const list = engineLevels()
    if (list && list.length > 0) {
      pinQualityLevel(list, heightForStreamId(props.streams, props.streamId))
    }
  }

  // Rebuild the control-bar pickers from the current props; each hides by
  // absence when its list is empty. Removing and re-adding is the
  // documented way to refresh a MenuButton's rows (addChild/removeChild).
  function rebuildPickers(): void {
    if (!player || !ready) {
      return
    }
    const bar = player.getChild('controlBar')
    if (!bar) {
      return
    }
    for (const name of ['RoomStreamMenu', 'RoomCaptionMenu']) {
      const existing = bar.getChild(name)
      if (existing) {
        bar.removeChild(existing)
      }
    }
    const position = Math.max(0, bar.children().length - 1)
    if (props.streams.length > 0) {
      const rows = [
        { id: null, label: 'Auto' },
        ...props.streams.map((item) => ({ id: item.id as string | null, label: item.label })),
      ]
      bar.addChild('RoomStreamMenu', { rows, current: props.streamId }, position)
    }
    if (props.captions.length > 0) {
      const rows = [
        { id: null, label: 'Default' },
        ...props.captions.map((item) => ({ id: item.id as string | null, label: item.label })),
      ]
      bar.addChild(
        'RoomCaptionMenu',
        { rows, current: props.captionId },
        position + (props.streams.length > 0 ? 1 : 0),
      )
    }
    applyQualityPin()
  }

  function wantedCaptionLabel(): string | null {
    if (props.captionId !== null) {
      return props.captions.find((track) => track.id === props.captionId)?.label ?? null
    }
    return props.captions.find((track) => track.isDefault)?.label ?? null
  }

  // Server caption tracks are added through the documented remote-track
  // API so the player (not direct DOM edits) owns them; selection only
  // flips the showing/disabled mode, never remounts the player.
  function rebuildTextTracks(): void {
    if (!player || !ready) {
      return
    }
    for (const track of remoteTracks) {
      try {
        player.removeRemoteTextTrack(track)
      } catch {
        // Already gone with a previous source.
      }
    }
    remoteTracks = []
    for (const track of props.captions) {
      if (track.src === '') {
        continue
      }
      try {
        const node = player.addRemoteTextTrack(
          {
            kind: track.kind === 'captions' ? 'captions' : 'subtitles',
            label: track.label,
            language: track.language ?? undefined,
            src: track.src,
          },
          true,
        )
        remoteTracks.push(node)
      } catch {
        // A malformed track must not break playback.
      }
    }
    applyCaptionMode()
  }

  function applyCaptionMode(): void {
    if (!player || !ready) {
      return
    }
    const wanted = wantedCaptionLabel()
    const managed = new Set(props.captions.map((track) => track.label))
    const list = player.textTracks() as unknown as {
      length: number
      [index: number]: { label?: string; mode: string }
    }
    for (let index = 0; index < list.length; index += 1) {
      const track = list[index]
      if (typeof track.label !== 'string' || !managed.has(track.label)) {
        continue
      }
      track.mode = wanted !== null && track.label === wanted ? 'showing' : 'disabled'
    }
  }

  // Extensionless local sources need an explicit MIME type or the
  // engine rejects them before any byte loads; HLS keeps its own type.
  function sourceFor(
    src: string,
    hls: boolean,
    mimeType: string | null,
  ): { src: string; type?: string } {
    if (hls) {
      return { src, type: 'application/x-mpegURL' }
    }
    return mimeType ? { src, type: mimeType } : { src }
  }

  // Progressive proxy URLs (`/api/media/proxy/{token}`) have no extension and
  // no MIME type, and Video.js rejects them. Ask the proxy for the upstream
  // Content-Type with a HEAD request first.
  async function proxyContentType(src: string): Promise<string | null> {
    try {
      const res = await fetch(src, { method: 'HEAD', credentials: 'same-origin' })
      const type = res.headers.get('content-type')?.split(';')[0].trim() ?? ''
      const playable =
        type.startsWith('video/') ||
        type.startsWith('audio/') ||
        type === 'application/vnd.apple.mpegurl' ||
        type === 'application/x-mpegurl'
      return playable ? type : null
    } catch {
      return null
    }
  }

  async function sourceForLoaded(
    src: string,
    hls: boolean,
    mimeType: string | null,
  ): Promise<{ src: string; type?: string }> {
    if (hls || mimeType || !src.startsWith('/api/media/proxy/')) {
      return sourceFor(src, hls, mimeType)
    }
    const type = await proxyContentType(src)
    return type ? { src, type } : { src }
  }

  // Latest request wins: a slow HEAD for an old source never overwrites a newer one.
  let sourceSeq = 0
  function applySource(src: string): void {
    const seq = ++sourceSeq
    void sourceForLoaded(src, props.useHls, props.mimeType).then((source) => {
      if (seq !== sourceSeq || !player) {
        return
      }
      try {
        player.src(source)
      } catch {
        // Tech mid-rebuild; the next snapshot retries.
      }
    })
  }

  // Play/pause/seek/rate primitives live in useVideoJsControls (same
  // exposed handle); the component keeps mount/dispose ownership here.
  const {
    play,
    pause,
    seek,
    setPlaybackRate,
    paused,
    currentTimeSec,
    playbackRateValue,
    getMediaElement,
  } = useVideoJsControls(
    () => player,
    () => emit('autoplay-blocked'),
  )

  onMounted(() => {
    if (!videoRef.value) {
      return
    }
    ensurePickerComponents()
    const instance = videojs(videoRef.value, {
      controls: true,
      autoplay: false,
      preload: 'auto',
      fill: true,
      responsive: true,
      playsinline: true,
      playbackRates: [0.5, 1, 1.25, 1.5, 2],
      userActions: { hotkeys: true },
    }) as EnginePlayer
    player = instance
    applySource(props.src)
    instance.on('play', () => emit('play'))
    instance.on('pause', () => emit('pause'))
    instance.on('seeking', () => emit('seeking'))
    instance.on('seeked', () => emit('seeked'))
    instance.on('waiting', () => emit('waiting'))
    instance.on('stalled', () => emit('stalled'))
    instance.on('playing', () => emit('playing'))
    instance.on('canplay', () => emit('canplay'))
    instance.on('loadstart', () => emit('loadstart'))
    instance.on('timeupdate', () => emit('timeupdate'))
    instance.on('ended', () => emit('ended'))
    instance.on('error', () => emit('error'))
    instance.on('room-stream-select', (event: unknown) => {
      emit('stream-change', (event as { id?: string | null } | null)?.id ?? null)
    })
    instance.on('room-caption-select', (event: unknown) => {
      emit('caption-change', (event as { id?: string | null } | null)?.id ?? null)
    })
    instance.ready(() => {
      ready = true
      try {
        instance.playbackRate(props.playbackRate)
      } catch {
        // Default rate stands; sync actions converge it.
      }
      rebuildTextTracks()
      rebuildPickers()
      const levels = engineLevels()
      levels?.on('addqualitylevel', () => applyQualityPin())
      emit('ready')
    })
  })

  watch(
    () => props.src,
    (next) => {
      if (!player || !ready || next === '') {
        return
      }
      applySource(next)
    },
  )

  watch(
    () => props.playbackRate,
    (next) => setPlaybackRate(next),
  )

  watch([() => props.streams, () => props.streamId], () => rebuildPickers())

  watch([() => props.captions, () => props.captionId], () => {
    rebuildTextTracks()
    rebuildPickers()
  })

  onBeforeUnmount(() => {
    ready = false
    remoteTracks = []
    if (player) {
      try {
        player.dispose()
      } catch {
        // Already disposed.
      }
      player = null
    }
  })

  defineExpose({
    play,
    pause,
    seek,
    setPlaybackRate,
    paused,
    currentTimeSec,
    playbackRateValue,
    getMediaElement,
  })
</script>

<template>
  <div class="w-full bg-black [&_.video-js]:h-full [&_.video-js]:w-full">
    <video ref="videoRef" class="video-js vjs-fill vjs-big-play-centered" playsinline />
  </div>
</template>
