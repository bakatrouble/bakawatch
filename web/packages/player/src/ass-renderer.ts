// The styled subtitle engine (JASSUB, libass compiled to WebAssembly). Only the overlay
// imports this module, and only when a viewer picks an ASS/SSA track, so the WASM payload
// stays out of every other page load.
import JASSUB from 'jassub';
import modernWasmWorkerUrl from 'jassub/dist/wasm/jassub-worker-modern.js?url';
import modernWasmUrl from 'jassub/dist/wasm/jassub-worker-modern.wasm?url';
import wasmWorkerUrl from 'jassub/dist/wasm/jassub-worker.js?url';
import wasmUrl from 'jassub/dist/wasm/jassub-worker.wasm?url';
// The library's own files, bundled as URLs (its README's custom-bundler form).
import jassubWorkerUrl from 'jassub/dist/worker/worker.js?worker&url';

import { playerDebugEnabled, playerLog } from './playerLog';

export interface AssRenderer {
    destroy: () => Promise<void>;
}

// A frame more than one video frame late (about 42 ms at 23.976 fps) is one the overlay
// visibly lagged behind. Smaller delays are the steady offset between the frame callback and
// presentation, and every frame has one, so they are not logged.
const LATE_FRAME_MS = 42;

// With the player debug log on (`bakawatch.debugPlayer` = "1"), JASSUB's frame stats are
// logged for each frame that was dropped or more than a frame late, with its media time.
// A flicker is matched against these stamps.
function logLateFrames(debug: NonNullable<InstanceType<typeof JASSUB>['debug']>): void {
    let dropped = 0;
    debug.onsubtitleFrameCallback = (_now, stats) => {
        const droppedNow = stats.droppedFrames - dropped;
        dropped = stats.droppedFrames;
        if (stats.frameDelay > LATE_FRAME_MS || droppedNow > 0) {
            playerLog('ass', 'late-frame', {
                dropped: droppedNow,
                droppedTotal: stats.droppedFrames,
                frameDelayMs: Math.round(stats.frameDelay),
                fps: Number(stats.fps.toFixed(1)),
                mediaTime: Number(stats.mediaTime.toFixed(3)),
                processingMs: Math.round(stats.processingDuration),
            });
        }
    };
}

// Draws the subtitle file at `subUrl` over `video`, synced to its playback time, with the
// item's own `fonts` (proxied URLs; the default font serves the rest). JASSUB places and
// sizes its own canvas on the video's box.
export function createAssRenderer(
    video: HTMLVideoElement,
    subUrl: string,
    fonts: readonly string[],
): AssRenderer {
    const instance = new JASSUB({
        debug: playerDebugEnabled(),
        fonts: [...fonts],
        modernWasmUrl,
        modernWasmWorkerUrl,
        subUrl,
        video,
        wasmUrl,
        wasmWorkerUrl,
        workerUrl: jassubWorkerUrl,
    });
    if (instance.debug) {
        logLateFrames(instance.debug);
    }
    return {
        destroy: () => instance.destroy(),
    };
}
