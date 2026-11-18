// YouTube IFrame API surface (SYNC-115): minimal typings for the parts of
// the official API this app uses (YT.Player constructor with
// videoId/playerVars/events; playVideo, pauseVideo, seekTo, getCurrentTime
// and friends from the IFrame Player API reference), the once-per-page
// script loader for https://www.youtube.com/iframe_api, and small readers
// for the control bar (rates, volume, captions via getOptions/getOption/
// setOption after onApiChange).
import { YOUTUBE_PLAYER_STATE } from './youtube'

// Subset of YT.Player used by the room player. Names match the official
// IFrame Player API reference exactly.
export interface YTPlayer {
  playVideo(): void
  pauseVideo(): void
  seekTo(seconds: number, allowSeekAhead: boolean): void
  getCurrentTime(): number
  getDuration(): number
  setPlaybackRate(rate: number): void
  getPlaybackRate(): number
  getAvailablePlaybackRates(): number[]
  setVolume(volume: number): void
  getVolume(): number
  mute(): void
  unMute(): void
  isMuted(): boolean
  getPlayerState(): number
  cueVideoById(videoId: string): void
  getOptions(module?: string): string[]
  getOption(module: string, option: string): unknown
  setOption(module: string, option: string, value: unknown): void
  destroy(): void
}

export interface YTNamespace {
  Player: new (
    element: HTMLElement,
    options: {
      videoId: string
      playerVars: Record<string, number | string>
      events: Record<string, (event: { data?: unknown; target: YTPlayer }) => void>
    },
  ) => YTPlayer
}

declare global {
  interface Window {
    YT?: YTNamespace & { PlayerState?: Record<string, number> }
    onYouTubeIframeAPIReady?: () => void
  }
}

const IFRAME_API_SRC = 'https://www.youtube.com/iframe_api'
let apiPromise: Promise<YTNamespace> | null = null

// Load the official IFrame API script once per page (the reference sample
// pattern: script tag + onYouTubeIframeAPIReady). Shared while in flight.
export function loadYouTubeApi(): Promise<YTNamespace> {
  if (window.YT?.Player) {
    return Promise.resolve(window.YT)
  }
  if (apiPromise) {
    return apiPromise
  }
  apiPromise = new Promise<YTNamespace>((resolve, reject) => {
    const previous = window.onYouTubeIframeAPIReady
    window.onYouTubeIframeAPIReady = () => {
      previous?.()
      if (window.YT?.Player) {
        resolve(window.YT)
      } else {
        apiPromise = null
        reject(new Error('youtube api ready without player'))
      }
    }
    const tag = document.createElement('script')
    tag.src = IFRAME_API_SRC
    tag.async = true
    tag.onerror = () => {
      apiPromise = null
      reject(new Error('youtube api script failed'))
    }
    document.head.appendChild(tag)
  })
  return apiPromise
}

export function readPlayerState(player: YTPlayer | null): number {
  if (!player) {
    return YOUTUBE_PLAYER_STATE.unstarted
  }
  try {
    return player.getPlayerState()
  } catch {
    return YOUTUBE_PLAYER_STATE.unstarted
  }
}

export interface PlayerClock {
  timeSec: number
  rate: number
}

export function readClock(player: YTPlayer | null): PlayerClock | null {
  if (!player) {
    return null
  }
  try {
    const timeSec = player.getCurrentTime()
    const rate = player.getPlaybackRate()
    if (!Number.isFinite(timeSec)) {
      return null
    }
    return {
      timeSec: Math.max(0, timeSec),
      rate: Number.isFinite(rate) && rate > 0 ? rate : 1,
    }
  } catch {
    return null
  }
}

export function readAvailableRates(player: YTPlayer | null): number[] | null {
  if (!player) {
    return null
  }
  try {
    const rates = player.getAvailablePlaybackRates()
    if (Array.isArray(rates) && rates.length > 0) {
      return [...rates].sort((a, b) => a - b)
    }
    return null
  } catch {
    return null
  }
}

export function readVolume(player: YTPlayer | null): { volume: number; muted: boolean } | null {
  if (!player) {
    return null
  }
  try {
    return {
      volume: Math.min(100, Math.max(0, Math.round(player.getVolume()))),
      muted: player.isMuted(),
    }
  } catch {
    return null
  }
}

export interface CaptionTrackInfo {
  code: string
  name: string
}

export interface CaptionSnapshot {
  tracks: CaptionTrackInfo[]
  selected: string | null
}

// Caption track list via the captions module (getOptions/getOption, filled
// after the player's onApiChange). Empty when the video has no captions.
export function readCaptions(player: YTPlayer | null): CaptionSnapshot {
  const empty: CaptionSnapshot = { tracks: [], selected: null }
  if (!player) {
    return empty
  }
  try {
    if (!(player.getOptions() ?? []).includes('captions')) {
      return empty
    }
    const list = player.getOption('captions', 'tracklist')
    const tracks = Array.isArray(list)
      ? list
          .filter(
            (track): track is { languageCode: string; languageName?: string } =>
              typeof track === 'object' &&
              track !== null &&
              typeof (track as { languageCode?: unknown }).languageCode === 'string',
          )
          .map((track) => ({
            code: track.languageCode,
            name: track.languageName ?? track.languageCode,
          }))
      : []
    const current = player.getOption('captions', 'track') as {
      languageCode?: unknown
    } | null
    return {
      tracks,
      selected: typeof current?.languageCode === 'string' ? current.languageCode : null,
    }
  } catch {
    return empty
  }
}

// An empty track object clears the caption track (no cc_load_policy set,
// so captions stay off unless the viewer picks a track).
export function setCaptionTrack(player: YTPlayer | null, code: string | null): boolean {
  if (!player) {
    return false
  }
  try {
    player.setOption('captions', 'track', code === null ? {} : { languageCode: code })
    return true
  } catch {
    return false
  }
}
