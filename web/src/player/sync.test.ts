import { describe, expect, it } from 'vitest'
import { decideSyncAction, type LocalPlayback, type RoomPlayback } from './sync'

function room(overrides: Partial<RoomPlayback> = {}): RoomPlayback {
  return {
    paused: false,
    positionSec: 5,
    playbackRate: 1,
    serverNowMs: 1000,
    currentIndex: 0,
    itemId: 'item-1',
    ...overrides,
  }
}

function local(overrides: Partial<LocalPlayback> = {}): LocalPlayback {
  return { paused: false, currentTimeSec: 5, playbackRate: 1, ...overrides }
}

describe('decideSyncAction', () => {
  it('emits nothing when already converged', () => {
    const decision = decideSyncAction(local(), room(), 1000, 0)
    expect(decision.actions).toEqual([])
    expect(decision.driftSec).toBe(0)
    expect(decision.expectedSec).toBe(5)
  })

  it('pauses when the room is paused but local is playing', () => {
    const decision = decideSyncAction(local(), room({ paused: true }), 1000, 0)
    expect(decision.actions).toContainEqual({ kind: 'pause' })
  })

  it('plays when the room is playing but local is paused', () => {
    const decision = decideSyncAction(local({ paused: true }), room(), 1000, 0)
    expect(decision.actions).toContainEqual({ kind: 'play' })
  })

  it('seeks past the drift threshold', () => {
    const decision = decideSyncAction(local({ currentTimeSec: 10 }), room(), 1000, 0)
    expect(decision.actions).toContainEqual({ kind: 'seek', targetSec: 5 })
    expect(decision.driftSec).toBe(5)
  })

  it('does not seek inside the threshold, even when ahead', () => {
    const decision = decideSyncAction(local({ currentTimeSec: 5.5 }), room(), 1000, 0)
    expect(decision.actions).not.toContainEqual({ kind: 'seek', targetSec: 5 })
  })

  it('catches up with a temporary rate while behind inside a wide threshold', () => {
    // rtt=4000 widens the seek threshold past the drift, reaching catch-up.
    const decision = decideSyncAction(local({ currentTimeSec: 3 }), room(), 1000, 4000)
    expect(decision.actions).toContainEqual({ kind: 'set-rate', rate: 1.4 })
  })

  it('restores the room rate once converged', () => {
    const decision = decideSyncAction(
      local({ currentTimeSec: 4.9, playbackRate: 1.4 }),
      room(),
      1000,
      0,
    )
    expect(decision.actions).toContainEqual({ kind: 'set-rate', rate: 1 })
  })

  it('holds a matching catch-up rate instead of flapping', () => {
    const decision = decideSyncAction(
      local({ currentTimeSec: 3, playbackRate: 1.4 }),
      room(),
      1000,
      4000,
    )
    expect(decision.actions).toEqual([])
  })
})
