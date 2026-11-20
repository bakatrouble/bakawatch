// Pure playback-sync math: expected playhead, drift thresholds, local
// rate catch-up, and the remote-seek freshness window. No DOM, no player.
export interface PlaybackSyncState {
    paused: boolean;
    playbackRate: number;
    timelineAnchorMs: number;
    serverNowMs: number;
}

// Floor for the absolute drift (seconds) before an authoritative seek.
export const DRIFT_THRESHOLD_SEC = 0.8;
// Catch-up band: drift inside (threshold, max] is closed with a temporary
// local rate instead of another hard seek.
export const CATCH_UP_MAX_SEC = 3.0;
export const CATCH_UP_BOOST = 1.4;
export const CATCH_UP_MAX_FACTOR = 1.5;
export const RATE_SCHEMA_MAX = 3;
// Drift at or below this restores the room rate after catch-up.
export const CATCH_UP_CLEAR_SEC = 0.35;
// A remote seek preview older than this is stale and no longer shown.
export const REMOTE_SEEK_STALE_MS = 2_500;

// Where the room clock says the playhead should be right now.
export function expectedTimeSec(state: PlaybackSyncState, nowMs: number): number {
    const anchorSec = Math.max(0, state.timelineAnchorMs / 1000);
    if (state.paused) {
        return anchorSec;
    }
    const elapsedSec = Math.max(0, (nowMs - state.serverNowMs) / 1000);
    return anchorSec + elapsedSec * state.playbackRate;
}

// The soft threshold grows with half-RTT so high-latency peers do not
// seek on every tick. It never drops below the floor.
export function driftThresholdSec(rttMs = 0, baseSec: number = DRIFT_THRESHOLD_SEC): number {
    const halfRttSec = Number.isFinite(rttMs) && rttMs > 0 ? rttMs / 2000 : 0;
    return Math.max(baseSec, halfRttSec + 0.25);
}

export function isBeyondThreshold(
    currentSec: number,
    expectedSec: number,
    thresholdSec: number,
): boolean {
    if (!Number.isFinite(currentSec) || !Number.isFinite(expectedSec)) {
        return false;
    }
    return Math.abs(currentSec - expectedSec) > thresholdSec;
}

// Temporary local rate that closes mid-range lag without a rebuffer.
// Applies only while behind; null means hold the current rate.
export function catchUpRate(roomRate: number, driftSec: number): number | null {
    if (!Number.isFinite(driftSec) || !Number.isFinite(roomRate) || roomRate <= 0) {
        return null;
    }
    const abs = Math.abs(driftSec);
    if (abs <= DRIFT_THRESHOLD_SEC || abs > CATCH_UP_MAX_SEC) {
        return null;
    }
    if (driftSec >= 0) {
        return null;
    }
    const boosted = roomRate * CATCH_UP_BOOST;
    const ceiling = Math.min(roomRate * CATCH_UP_MAX_FACTOR, RATE_SCHEMA_MAX);
    return Math.min(ceiling, Math.max(roomRate, boosted));
}

export interface RemoteSeekPreview {
    active: boolean;
    userId: string | null;
    targetMs: number;
    updatedAt: number;
}

// True while another user is actively scrubbing: their preview is fresh
// and it is not our own. The room page shows the overlay and the player
// suppresses local seek echoes for the lockout window instead.
export function isRemoteSeekActive(
    preview: RemoteSeekPreview | null,
    selfId: string | null,
    nowMs: number = Date.now(),
    staleMs: number = REMOTE_SEEK_STALE_MS,
): boolean {
    if (preview?.active !== true) {
        return false;
    }
    if (selfId !== null && preview.userId === selfId) {
        return false;
    }
    if (!Number.isFinite(preview.updatedAt) || preview.updatedAt <= 0) {
        return true;
    }
    return nowMs - preview.updatedAt <= staleMs;
}
