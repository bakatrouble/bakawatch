// The room's playback rate as sent in playback:rate. The server rejects values
// outside 0.25 to 3 rather than clamping them, so the client clamps first.

export const ROOM_RATE_MIN = 0.25;
export const ROOM_RATE_MAX = 3;

export function clampRoomRate(rate: number): number {
    return Math.min(ROOM_RATE_MAX, Math.max(ROOM_RATE_MIN, rate));
}

export function roomRateFrame(roomId: string, rate: number) {
    return { type: 'playback:rate' as const, roomId, playbackRate: clampRoomRate(rate) };
}
