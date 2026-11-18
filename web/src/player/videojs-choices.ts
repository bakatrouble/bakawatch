// Pure option-mapping helpers for the hand-rolled video.js control-bar
// pickers. The quality menu mirrors the HLS engine's level list (bundled
// VHS via videojs-contrib-quality-levels): index -1 means automatic (ABR),
// any other index pins that level. The caption menu mirrors the server's
// CaptionChoice list. No DOM or player access here so vitest can cover it.
import type { CaptionChoice, StreamChoice } from './media-choices'

// One HLS rendition as exposed by the engine's quality-level list.
export interface HlsLevelInfo {
  height: number | null
  bandwidth: number | null
}

// One quality menu row. `index` matches the engine level position so the
// player can pin it directly; -1 selects automatic rendition switching.
export interface QualityLevelOption {
  index: number
  label: string
}

// Auto is always first; the rest sort best-first by height, then bandwidth.
// Levels without a height keep input order at the end with a kbps fallback
// label (or a positional label when bandwidth is unknown too).
export function levelOptionsFor(levels: HlsLevelInfo[]): QualityLevelOption[] {
  const options: QualityLevelOption[] = [{ index: -1, label: 'Auto' }]
  const ranked = levels.map((level, index) => ({ level, index }))
  ranked.sort((a, b) => {
    const ha = a.level.height
    const hb = b.level.height
    if (ha !== null && hb !== null && ha !== hb) {
      return hb - ha
    }
    if (ha !== null && hb === null) {
      return -1
    }
    if (ha === null && hb !== null) {
      return 1
    }
    const ba = a.level.bandwidth ?? 0
    const bb = b.level.bandwidth ?? 0
    if (ba !== bb) {
      return bb - ba
    }
    return a.index - b.index
  })
  for (const { level, index } of ranked) {
    options.push({ index, label: levelLabelFor(level, index) })
  }
  return options
}

function levelLabelFor(level: HlsLevelInfo, index: number): string {
  if (level.height !== null && Number.isFinite(level.height) && level.height > 0) {
    return `${level.height}p`
  }
  if (level.bandwidth !== null && Number.isFinite(level.bandwidth) && level.bandwidth > 0) {
    return `${Math.round(level.bandwidth / 1000)} kbps`
  }
  return `Level ${index + 1}`
}

// One caption menu row; `id` is the CaptionChoice id the page already uses
// for the caption-change event, so the picker emits the same signal.
export interface CaptionMenuOption {
  id: string
  label: string
}

export function captionOptionsFor(captions: CaptionChoice[]): CaptionMenuOption[] {
  return captions.map((track) => ({ id: track.id, label: track.label }))
}

// The stream height the player should pin for a chosen StreamChoice id, or
// null for auto (the default stream or an unknown id keeps ABR enabled).
export function heightForStreamId(streams: StreamChoice[], id: string | null): number | null {
  if (id === null) {
    return null
  }
  const match = streams.find((stream) => stream.id === id) ?? null
  if (!match || match.height === null) {
    return null
  }
  return match.height > 0 ? match.height : null
}

// One engine rendition the player can pin. Mirrors the documented
// videojs-contrib-quality-levels shape: setting enabled pins (true) or
// releases (false) the rendition; enabling every level is auto (-1).
export interface PinnableLevel {
  height?: number
  enabled?: boolean
}

export interface PinnableLevelList {
  readonly length: number
  [index: number]: PinnableLevel
}

// Pin the engine rendition matching the chosen height; null (auto)
// re-enables every level so ABR decides again. An unknown height releases
// all levels instead of disabling playback.
export function pinQualityLevel(list: PinnableLevelList, wantedHeight: number | null): void {
  const enableAll = (): void => {
    for (let index = 0; index < list.length; index += 1) {
      list[index].enabled = true
    }
  }
  if (wantedHeight === null) {
    enableAll()
    return
  }
  let matched = false
  for (let index = 0; index < list.length; index += 1) {
    const isMatch = list[index].height === wantedHeight
    list[index].enabled = isMatch
    matched = matched || isMatch
  }
  if (!matched) {
    enableAll()
  }
}
