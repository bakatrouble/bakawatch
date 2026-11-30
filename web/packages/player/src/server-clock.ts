// Client estimate of server wall time, blended from session:clock wall
// stamps (serverNowMs). New stamps move a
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

function observeRttMs(rttMs: number): number {
    if (!Number.isFinite(rttMs) || rttMs < 0) {
        return lastRttMs;
    }
    lastRttMs = lastRttMs <= 0 ? rttMs : lastRttMs * (1 - RTT_BLEND) + rttMs * RTT_BLEND;
    return lastRttMs;
}

// Estimate the offset so that `clientNow + offset ≈ serverNow`.
// A known round-trip time buys the classic half-RTT correction.
function estimateOffsetMs(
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
    const verdict = commitSample(sample);
    playerLog('clock', verdict, { offsetMs, rttMs: effectiveRtt, sample, serverNowMs });
    return offsetMs;
}

function commitSample(sample: number): string {
    if (!hasSample) {
        offsetMs = sample;
        hasSample = true;
        return 'first';
    }
    if (Math.abs(sample - offsetMs) <= OUTLIER_MS) {
        offsetMs = offsetMs * (1 - OFFSET_BLEND) + sample * OFFSET_BLEND;
        return 'blended';
    }
    return 'rejected-outlier';
}

// Wall time on the server clock, for drift and expected-playhead math.
export function serverNowEstimateMs(clientNowMs: number = Date.now()): number {
    return clientNowMs + offsetMs;
}
