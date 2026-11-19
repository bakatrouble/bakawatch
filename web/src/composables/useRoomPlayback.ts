// Room playback senders (extracted from Room.vue to keep the page under
// the file cap): the playback:* control sender plus the seek:preview
// sender, each gated on the caller's mutate/join state.

import { playerLog } from '../player/playerLog'
import type { RoomSocket } from '../realtime/ws'
import { logSeekPreview } from '../telemetry/events'

export type PlaybackSendType = 'playback:play' | 'playback:pause' | 'playback:seek'

export function useRoomPlayback(options: {
  socket: RoomSocket
  getRoomId: () => string
  canSend: () => boolean
  isConnected: () => boolean
  isSnapshotSeen: () => boolean
}) {
  const { socket, getRoomId, canSend, isConnected, isSnapshotSeen } = options

  function sendPlayback(type: PlaybackSendType, positionMs?: number): void {
    if (!canSend()) {
      return
    }
    const field = type === 'playback:seek' ? 'targetMs' : 'currentTimeMs'
    playerLog('send', type, { [field]: positionMs ?? null })
    socket.send({
      type,
      roomId: getRoomId(),
      ...(positionMs !== undefined ? { [field]: positionMs } : {}),
    })
  }

  function sendSeekPreview(active: boolean, targetMs: number | null): void {
    if (!canSend() || !isConnected() || !isSnapshotSeen()) {
      return
    }
    logSeekPreview(active, targetMs)
    socket.send({
      type: 'seek:preview',
      roomId: getRoomId(),
      active,
      ...(active && targetMs !== null ? { targetMs } : {}),
    })
  }

  return { sendPlayback, sendSeekPreview }
}
