// Applies room:control to the player: parses the flat S2C frames the
// generated union does not cover, decides the minimal correction, and
// carries the remote-seek lockout the player component enforces.
import type { RoomRole } from '../api/ws-types'
import type { WireMessage } from '../realtime/ws'
import {
  CATCH_UP_CLEAR_SEC,
  catchUpRate,
  driftThresholdSec,
  expectedTimeSec,
  isBeyondThreshold,
  type RemoteSeekPreview,
} from './playback-sync'

export type { RemoteSeekPreview }

// Local echo of a remote change is swallowed for this long so applying
// room:control never sends the same mutation straight back.
export const REMOTE_SEEK_LOCKOUT_MS = 750

export interface RoomPlayback {
  paused: boolean
  positionSec: number
  playbackRate: number
  serverNowMs: number
  currentIndex: number | null
  itemId: string | null
}

export interface LocalPlayback {
  paused: boolean
  currentTimeSec: number
  playbackRate: number
}

// Local presence heartbeat snapshot (SYNC-94): what the player reports via
// participant:update. `error` is null while the player is healthy.
export interface PresenceSnapshot {
  paused: boolean
  loading: boolean
  error: string | null
  currentTimeMs: number
}

export type SyncAction =
  | { kind: 'play' }
  | { kind: 'pause' }
  | { kind: 'seek'; targetSec: number }
  | { kind: 'set-rate'; rate: number }

export interface SyncDecision {
  actions: SyncAction[]
  driftSec: number | null
  expectedSec: number
}

function asNumber(value: unknown): number | null {
  return typeof value === 'number' && Number.isFinite(value) ? value : null
}

function asString(value: unknown): string | null {
  return typeof value === 'string' ? value : null
}

// room:control carries the instant room clock. Returns null when the
// frame carries no usable clock fields at all.
export function toRoomPlayback(message: WireMessage): RoomPlayback | null {
  const paused = message.paused
  const positionMs = asNumber(message.positionMs) ?? asNumber(message.currentTimeMs)
  const positionSec = asNumber(message.positionSec)
  const hasClock = typeof paused === 'boolean' || positionMs !== null || positionSec !== null
  if (!hasClock) {
    return null
  }
  const position = positionMs !== null ? positionMs / 1000 : (positionSec ?? 0)
  const rate = asNumber(message.playbackRate) ?? asNumber(message.rate) ?? 1
  const serverNowMs = asNumber(message.serverNowMs) ?? Date.now()
  const index = asNumber(message.currentIndex)
  return {
    paused: typeof paused === 'boolean' ? paused : true,
    positionSec: Math.max(0, position),
    playbackRate: rate > 0 ? rate : 1,
    serverNowMs,
    currentIndex: index !== null && index >= 0 ? Math.floor(index) : null,
    itemId: asString(message.itemId),
  }
}

// session:capabilities decides who may mutate (PLAN §2.4): owner and
// moderator may, guests may not. Unknown shapes fail closed to null.
export function toRoomRole(message: WireMessage): RoomRole | null {
  const role = asString(message.role) ?? asString(message.roomRole)
  return role === 'owner' || role === 'moderator' || role === 'guest' ? role : null
}

// An in-progress scrub by another user, when the frame carries one.
export function toSeekPreview(message: WireMessage): RemoteSeekPreview | null {
  const raw = message.seekPreview
  if (typeof raw !== 'object' || raw === null) {
    return null
  }
  const preview = raw as Record<string, unknown>
  if (preview.active !== true) {
    return null
  }
  const targetMs = asNumber(preview.targetMs) ?? 0
  const updatedAt = asNumber(preview.updatedAt) ?? 0
  const userId = asString(preview.userId)
  return { active: true, userId, targetMs: Math.max(0, targetMs), updatedAt }
}

export function readCurrentIndex(message: WireMessage): number | null {
  const index = asNumber(message.currentIndex)
  return index !== null && index >= 0 ? Math.floor(index) : null
}

// Minimal correction that converges the local playhead onto the room
// clock: pause/play first, a hard seek past the threshold, rate
// catch-up while behind inside the band, and room-rate restore once
// converged. Never seeks while paused beyond clamping to the anchor.
export function decideSyncAction(
  local: LocalPlayback,
  room: RoomPlayback,
  nowMs: number,
  rttMs: number,
): SyncDecision {
  const expectedSec = expectedTimeSec(
    {
      paused: room.paused,
      playbackRate: room.playbackRate,
      timelineAnchorMs: room.positionSec * 1000,
      serverNowMs: room.serverNowMs,
    },
    nowMs,
  )
  const actions: SyncAction[] = []
  if (room.paused && !local.paused) {
    actions.push({ kind: 'pause' })
  }
  if (!room.paused && local.paused) {
    actions.push({ kind: 'play' })
  }
  const driftSec =
    Number.isFinite(local.currentTimeSec) && Number.isFinite(expectedSec)
      ? local.currentTimeSec - expectedSec
      : null
  const threshold = driftThresholdSec(rttMs)
  if (driftSec !== null && isBeyondThreshold(local.currentTimeSec, expectedSec, threshold)) {
    actions.push({ kind: 'seek', targetSec: Math.max(0, expectedSec) })
  } else if (driftSec !== null && !room.paused) {
    const catchUp = catchUpRate(room.playbackRate, driftSec)
    if (catchUp !== null && Math.abs(local.playbackRate - catchUp) > 0.01) {
      actions.push({ kind: 'set-rate', rate: catchUp })
    } else if (
      catchUp === null &&
      Math.abs(driftSec) <= CATCH_UP_CLEAR_SEC &&
      Math.abs(local.playbackRate - room.playbackRate) > 0.01
    ) {
      actions.push({ kind: 'set-rate', rate: room.playbackRate })
    }
  }
  return { actions, driftSec, expectedSec }
}
