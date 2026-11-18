// Playback controls for the VideoJsPlayer wrapper (extracted from
// VideoJsPlayer.vue to keep the component under the file cap): the
// play/pause/seek/rate primitives plus the state readers RoomPlayer maps
// upward. The engine instance is read through `getPlayer`, so mount and
// dispose in the component stay the single owner; autoplay-blocked retries
// report through `notifyAutoplayBlocked`.
import type Player from 'video.js/dist/types/player'

export function useVideoJsControls(
  getPlayer: () => Player | null,
  notifyAutoplayBlocked: () => void,
) {
  function play(): void {
    const player = getPlayer()
    if (!player) {
      return
    }
    try {
      const result = player.play()
      if (result && typeof (result as Promise<void>).catch === 'function') {
        ;(result as Promise<void>).catch((error: unknown) => {
          if ((error as { name?: string } | null)?.name === 'NotAllowedError' && player) {
            player.muted(true)
            notifyAutoplayBlocked()
            try {
              const retry = player.play()
              if (retry && typeof (retry as Promise<void>).catch === 'function') {
                ;(retry as Promise<void>).catch(() => {})
              }
            } catch {
              // The room shows a play prompt; the next tick retries.
            }
          }
        })
      }
    } catch {
      // Tech mid-rebuild; the next room:control tick retries.
    }
  }

  function pause(): void {
    const player = getPlayer()
    try {
      player?.pause()
    } catch {
      // Tech mid-rebuild; the next room:control tick retries.
    }
  }

  function seek(targetSec: number): void {
    const player = getPlayer()
    if (!player) {
      return
    }
    try {
      player.currentTime(Math.max(0, targetSec))
    } catch {
      // Tech mid-rebuild; the next room:control tick retries.
    }
  }

  function setPlaybackRate(rate: number): void {
    const player = getPlayer()
    if (!player || !Number.isFinite(rate) || rate <= 0) {
      return
    }
    try {
      player.playbackRate(rate)
    } catch {
      // Tech mid-rebuild; the next room:control tick retries.
    }
  }

  function paused(): boolean {
    try {
      return getPlayer()?.paused() ?? true
    } catch {
      return true
    }
  }

  function currentTimeSec(): number {
    try {
      const time = Number(getPlayer()?.currentTime())
      return Number.isFinite(time) ? time : 0
    } catch {
      return 0
    }
  }

  function playbackRateValue(): number {
    try {
      const rate = Number(getPlayer()?.playbackRate())
      return Number.isFinite(rate) && rate > 0 ? rate : 1
    } catch {
      return 1
    }
  }

  function getMediaElement(): HTMLVideoElement | null {
    const tech = getPlayer()?.el()?.querySelector('video')
    return tech instanceof HTMLVideoElement ? tech : null
  }

  return {
    play,
    pause,
    seek,
    setPlaybackRate,
    paused,
    currentTimeSec,
    playbackRateValue,
    getMediaElement,
  }
}

export type VideoJsControls = ReturnType<typeof useVideoJsControls>
