// Playback debug log: one browser-console line per player state change,
// remote action, sync decision and playback command sent. Dev builds log by
// default; production builds log when localStorage `bakawatch.debugPlayer` is
// "1". Console only: nothing here reaches the telemetry exporters.
import { guarded } from '@bakawatch/shared/utils/guard.ts';
import { useEventListener } from '@vueuse/core';

const MEDIA_EVENTS = [
    'loadstart',
    'emptied',
    'loadedmetadata',
    'loadeddata',
    'canplay',
    'canplaythrough',
    'play',
    'playing',
    'pause',
    'waiting',
    'stalled',
    'seeking',
    'seeked',
    'ended',
    'ratechange',
    'durationchange',
    'volumechange',
    'suspend',
    'abort',
    'error',
] as const;

export function playerDebugEnabled(): boolean {
    if (import.meta.env.DEV) {
        return true;
    }
    return guarded(
        'playerLog.playerDebugEnabled:',
        () => {
            return window.localStorage.getItem('bakawatch.debugPlayer') === '1';
        },
        false,
    );
}

function stamp(): string {
    return new Date().toISOString().slice(11, 23);
}

/** Compact state of one media element; null when there is none. */
export function mediaSnapshot(media: HTMLMediaElement | null): Record<string, unknown> {
    if (!media) {
        return { media: null };
    }
    const ranges = media.buffered;
    const bufferedEnd = ranges.length > 0 ? ranges.end(ranges.length - 1) : 0;
    return {
        bufferedEnd: Number(bufferedEnd.toFixed(3)),
        duration: Number.isFinite(media.duration) ? Number(media.duration.toFixed(3)) : null,
        ended: media.ended,
        error: media.error?.code ?? null,
        networkState: media.networkState,
        paused: media.paused,
        rate: media.playbackRate,
        readyState: media.readyState,
        seeking: media.seeking,
        src: media.currentSrc.slice(0, 120),
        time: Number(media.currentTime.toFixed(3)),
    };
}

export function playerLog(
    source: string,
    event: string,
    detail: Record<string, unknown> = {},
): void {
    if (!playerDebugEnabled()) {
        return;
    }
    console.debug(`[player ${stamp()}] ${source}: ${event} ${JSON.stringify(detail)}`);
}

let mediaLogInstalled = false;

/**
 * Log every media element event (play, pause, seeking, seeked, ended,
 * waiting, stalled, error, ...) with the element state. One capture-phase
 * listener on document receives the non-bubbling media events from any
 * element, including the one inside hlsjs-video. Installed once.
 */
export function installMediaDebugLog(): void {
    if (mediaLogInstalled || typeof document === 'undefined') {
        return;
    }
    mediaLogInstalled = true;
    // One capture-phase listener for every non-bubbling media event, as
    // before; event.type carries the same name the per-type closure logged.
    useEventListener(
        document,
        [...MEDIA_EVENTS],
        (event) => {
            if (playerDebugEnabled() && event.target instanceof HTMLMediaElement) {
                playerLog('media', event.type, mediaSnapshot(event.target));
            }
        },
        { capture: true },
    );
}
