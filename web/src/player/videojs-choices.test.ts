import { describe, expect, it } from 'vitest'
import type { StreamChoice } from './media-choices'
import {
  captionOptionsFor,
  heightForStreamId,
  levelOptionsFor,
  type PinnableLevelList,
  pinQualityLevel,
} from './videojs-choices'

function stream(overrides: Partial<StreamChoice> & { id: string }): StreamChoice {
  return { label: overrides.id, src: '', height: null, adaptive: false, ...overrides }
}

describe('levelOptionsFor', () => {
  it('always starts with auto at index -1', () => {
    expect(levelOptionsFor([])).toEqual([{ index: -1, label: 'Auto' }])
    expect(levelOptionsFor([{ height: 720, bandwidth: 1_000_000 }])[0]).toEqual({
      index: -1,
      label: 'Auto',
    })
  })

  it('sorts best-first by height and keeps engine indexes', () => {
    const options = levelOptionsFor([
      { height: 360, bandwidth: 800_000 },
      { height: 1080, bandwidth: 5_000_000 },
      { height: 720, bandwidth: 2_500_000 },
    ])
    expect(options).toEqual([
      { index: -1, label: 'Auto' },
      { index: 1, label: '1080p' },
      { index: 2, label: '720p' },
      { index: 0, label: '360p' },
    ])
  })

  it('falls back to kbps or positional labels without a height', () => {
    const options = levelOptionsFor([
      { height: null, bandwidth: 1_200_000 },
      { height: null, bandwidth: null },
    ])
    expect(options).toEqual([
      { index: -1, label: 'Auto' },
      { index: 0, label: '1200 kbps' },
      { index: 1, label: 'Level 2' },
    ])
  })
})

describe('captionOptionsFor', () => {
  it('maps caption choices to id and label rows', () => {
    expect(
      captionOptionsFor([
        {
          id: 'en',
          label: 'English',
          language: 'en',
          kind: 'subtitles',
          isDefault: true,
          src: 'a',
        },
        {
          id: 'de',
          label: 'Deutsch',
          language: 'de',
          kind: 'subtitles',
          isDefault: false,
          src: 'b',
        },
      ]),
    ).toEqual([
      { id: 'en', label: 'English' },
      { id: 'de', label: 'Deutsch' },
    ])
  })

  it('returns an empty list when there are no captions', () => {
    expect(captionOptionsFor([])).toEqual([])
  })
})

describe('heightForStreamId', () => {
  const streams = [
    stream({ id: 'auto', adaptive: true }),
    stream({ id: 'hd', height: 720 }),
    stream({ id: 'full', height: 1080 }),
  ]

  it('returns null for auto and unknown ids', () => {
    expect(heightForStreamId(streams, null)).toBeNull()
    expect(heightForStreamId(streams, 'auto')).toBeNull()
    expect(heightForStreamId(streams, 'missing')).toBeNull()
  })

  it('returns the chosen stream height', () => {
    expect(heightForStreamId(streams, 'hd')).toBe(720)
    expect(heightForStreamId(streams, 'full')).toBe(1080)
  })
})

describe('pinQualityLevel', () => {
  function levels(): PinnableLevelList {
    const items = [{ height: 360 }, { height: 720 }, { height: 1080 }]
    return { length: items.length, 0: items[0], 1: items[1], 2: items[2] }
  }

  it('enables every level for auto', () => {
    const list = levels()
    list[0].enabled = false
    pinQualityLevel(list, null)
    expect([list[0].enabled, list[1].enabled, list[2].enabled]).toEqual([true, true, true])
  })

  it('pins only the matching height', () => {
    const list = levels()
    pinQualityLevel(list, 720)
    expect([list[0].enabled, list[1].enabled, list[2].enabled]).toEqual([false, true, false])
  })

  it('releases all levels when nothing matches', () => {
    const list = levels()
    pinQualityLevel(list, 2160)
    expect([list[0].enabled, list[1].enabled, list[2].enabled]).toEqual([true, true, true])
  })
})
