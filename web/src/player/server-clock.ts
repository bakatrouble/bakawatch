// Client estimate of server wall time, blended from true send-time wall
// stamps (presence:batch serverTimeMs, session:clock). New stamps move a
// running offset with an exponential average; lone wild samples are
// ignored so one bad stamp cannot yank the estimate.
import { playerLog } from './playerLog';

const OUTLIER_MS = 10_000;
const OFFSET_BLEND = 0.2;
const RTT_BLEND = 0.3;

let offsetMs = 0;
let hasSample = false;
let lastRttMs = 0;

export function getLastRttMs(): number {
    return lastRttMs;
}

export function observeRttMs(rttMs: number): number {
    if (!Number.isFinite(rttMs) || rttMs < 0) {
        return lastRttMs;
    }
    lastRttMs = lastRttMs <= 0 ? rttMs : lastRttMs * (1 - RTT_BLEND) + rttMs * RTT_BLEND;
    return lastRttMs;
}

// Estimate the offset so that `clientNow + offset ≈ serverNow`.
// A known round-trip time buys the classic half-RTT correction.
export function estimateOffsetMs(
    serverNowMs: number,
    clientNowMs: number = Date.now(),
    rttMs = 0,
): number {
    const halfRtt = Number.isFinite(rttMs) && rttMs > 0 ? rttMs / 2 : 0;
    return serverNowMs + halfRtt - clientNowMs;
}

// Fold one server wall stamp into the running offset.
export function observeServerNowMs(
    serverNowMs: number,
    clientNowMs: number = Date.now(),
    rttMs?: number,
): number {
    if (!Number.isFinite(serverNowMs)) {
        return offsetMs;
    }
    const effectiveRtt =
        rttMs !== undefined && Number.isFinite(rttMs) && rttMs > 0 ? rttMs : lastRttMs;
    if (rttMs !== undefined && Number.isFinite(rttMs) && rttMs > 0) {
        observeRttMs(rttMs);
    }
    const sample = estimateOffsetMs(serverNowMs, clientNowMs, effectiveRtt);
    let verdict = 'first';
    if (!hasSample) {
        offsetMs = sample;
        hasSample = true;
    } else if (Math.abs(sample - offsetMs) <= OUTLIER_MS) {
        offsetMs = offsetMs * (1 - OFFSET_BLEND) + sample * OFFSET_BLEND;
        verdict = 'blended';
    } else {
        verdict = 'rejected-outlier';
    }
    playerLog('clock', verdict, { serverNowMs, sample, offsetMs, rttMs: effectiveRtt });
    return offsetMs;
}

// Wall time on the server clock, for drift and expected-playhead math.
export function serverNowEstimateMs(clientNowMs: number = Date.now()): number {
    return clientNowMs + offsetMs;
}

export function resetServerClock(): void {
    offsetMs = 0;
    hasSample = false;
    lastRttMs = 0;
}
